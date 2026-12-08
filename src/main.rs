//! Clipcod: a menu bar clipboard history for macOS.
//!
//! - Polls the general pasteboard for new text and image (PNG/TIFF) entries.
//! - Shows history in a status bar menu and in a popup at the mouse on a global hotkey.
//! - Picking an entry copies it back and (optionally) pastes it into the frontmost app.

#![allow(unused_unsafe)]

mod secret;
mod store;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::str::FromStr;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{define_class, msg_send, sel, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBitmapImageRep, NSEvent, NSEventModifierFlags,
    NSImage, NSMenu, NSMenuItem, NSPasteboard, NSPasteboardType, NSPasteboardTypeHTML,
    NSPasteboardTypePNG, NSPasteboardTypeRTF, NSPasteboardTypeString, NSPasteboardTypeTIFF,
    NSRunningApplication, NSStatusBar, NSStatusItem, NSWorkspace,
};
use objc2_foundation::{
    NSData, NSDictionary, NSNumber, NSObjectProtocol, NSSize, NSString, NSTimer,
    NSURLIsExcludedFromBackupKey, NSURL,
};

use store::{Config, Entry, History, ImageKind};

/// Thumbnail bounding box in the menu, in points.
const THUMB_W: f64 = 96.0;
const THUMB_H: f64 = 48.0;

const POLL_INTERVAL: f64 = 0.5;
const HISTORY_SIZES: &[usize] = &[10, 20, 50, 100, 200, 500];
const INLINE_SIZES: &[usize] = &[0, 5, 10, 15, 20];
/// "Delete Clips After" choices in days; 0 = never.
const AGE_CHOICES: &[u32] = &[0, 1, 3, 7, 14, 30, 90];
/// How often to look for expired clips, in seconds.
const EXPIRE_CHECK_SECS: u64 = 60;
const HOTKEYS: &[(&str, &str)] = &[
    ("cmd+shift+v", "⇧⌘V"),
    ("cmd+alt+v", "⌥⌘V"),
    ("cmd+ctrl+v", "⌃⌘V"),
    ("ctrl+shift+v", "⌃⇧V"),
    ("cmd+shift+c", "⇧⌘C"),
];
/// Shown instead of a hidden entry's text; fixed length so it does not give away the size.
const MASK: &str = "••••••••";

// ---------------------------------------------------------------------------
// Quartz / Accessibility bits not covered by objc2 crates

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: *const c_void;
    fn CGEventSourceCreate(state: i32) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(source: *mut c_void, keycode: u16, down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *const c_void);
}

const KVK_ANSI_V: u16 = 9;
const CG_EVENT_FLAG_COMMAND: u64 = 0x0010_0000;
const CG_SESSION_STATE_COMBINED: i32 = 0;
const CG_HID_EVENT_TAP: u32 = 0;

fn ask_for_accessibility() -> bool {
    unsafe {
        let key: &NSString = &*(kAXTrustedCheckOptionPrompt as *const NSString);
        let yes = NSNumber::new_bool(true);
        let opts = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[&*yes as &AnyObject]);
        AXIsProcessTrustedWithOptions(Retained::as_ptr(&opts) as *const c_void)
    }
}

fn send_cmd_v() {
    unsafe {
        let src = CGEventSourceCreate(CG_SESSION_STATE_COMBINED);
        for down in [true, false] {
            let ev = CGEventCreateKeyboardEvent(src, KVK_ANSI_V, down);
            if ev.is_null() {
                continue;
            }
            CGEventSetFlags(ev, CG_EVENT_FLAG_COMMAND);
            CGEventPost(CG_HID_EVENT_TAP, ev);
            CFRelease(ev);
        }
        if !src.is_null() {
            CFRelease(src);
        }
    }
}

// ---------------------------------------------------------------------------
// App state (main thread only)

struct App {
    config: Config,
    history: History,
    status_item: Retained<NSStatusItem>,
    controller: Retained<Controller>,
    last_change: isize,
    hotkey_manager: Option<GlobalHotKeyManager>,
    hotkey: Option<HotKey>,
    hotkey_error: Option<String>,
    prev_app: Option<Retained<NSRunningApplication>>,
    /// Menu thumbnails keyed by image file name.
    thumbs: HashMap<String, Retained<NSImage>>,
    last_expire_check: u64,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.borrow_mut().as_mut().map(f))
}

// ---------------------------------------------------------------------------
// Objective-C target for menu actions and timers

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClipcodController"]
    struct Controller;

    impl Controller {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            poll_pasteboard();
            poll_hotkey();
            expire_old();
        }

        #[unsafe(method(deleteItem:))]
        fn delete_item(&self, sender: &NSMenuItem) {
            let removed = with_app(|app| {
                let ok = app.history.remove(sender.tag() as usize);
                if ok {
                    history_changed(app);
                }
                ok
            })
            .unwrap_or(false);
            if removed {
                rebuild_status_menu();
            }
        }

        #[unsafe(method(setMaxAge:))]
        fn set_max_age(&self, sender: &NSMenuItem) {
            update_config(|c| c.max_age_days = AGE_CHOICES[sender.tag() as usize]);
            with_app(|a| a.last_expire_check = 0);
            expire_old();
        }

        #[unsafe(method(toggleBackup:))]
        fn toggle_backup(&self, _sender: &NSMenuItem) {
            update_config(|c| c.exclude_from_backups = !c.exclude_from_backups);
            if let Some(on) = with_app(|a| a.config.exclude_from_backups) {
                set_backup_exclusion(on);
            }
        }

        #[unsafe(method(pick:))]
        fn pick(&self, sender: &NSMenuItem) {
            pick_item(sender.tag() as usize, false);
        }

        /// The ⌥ alternate of a formatted entry: the opposite of the default paste style.
        #[unsafe(method(pickAlt:))]
        fn pick_alt(&self, sender: &NSMenuItem) {
            pick_item(sender.tag() as usize, true);
        }

        #[unsafe(method(doPaste:))]
        fn do_paste(&self, _timer: &NSTimer) {
            send_cmd_v();
        }

        #[unsafe(method(clearHistory:))]
        fn clear_history(&self, _sender: &NSMenuItem) {
            with_app(|app| {
                app.history.clear();
                app.history.gc_images();
                app.thumbs.clear();
                History::delete_file();
            });
            rebuild_status_menu();
        }

        #[unsafe(method(setMaxHistory:))]
        fn set_max_history(&self, sender: &NSMenuItem) {
            update_config(|c| c.max_history = HISTORY_SIZES[sender.tag() as usize]);
        }

        #[unsafe(method(setInline:))]
        fn set_inline(&self, sender: &NSMenuItem) {
            update_config(|c| c.inline_items = INLINE_SIZES[sender.tag() as usize]);
        }

        #[unsafe(method(setHotkey:))]
        fn set_hotkey(&self, sender: &NSMenuItem) {
            update_config(|c| c.hotkey = HOTKEYS[sender.tag() as usize].0.to_string());
        }

        #[unsafe(method(togglePaste:))]
        fn toggle_paste(&self, _sender: &NSMenuItem) {
            update_config(|c| c.paste_on_select = !c.paste_on_select);
            let wants = with_app(|a| a.config.paste_on_select).unwrap_or(false);
            if wants && unsafe { !AXIsProcessTrusted() } {
                ask_for_accessibility();
            }
        }

        #[unsafe(method(togglePersist:))]
        fn toggle_persist(&self, _sender: &NSMenuItem) {
            update_config(|c| c.persist_history = !c.persist_history);
        }

        #[unsafe(method(toggleConcealed:))]
        fn toggle_concealed(&self, _sender: &NSMenuItem) {
            update_config(|c| c.ignore_concealed = !c.ignore_concealed);
        }

        #[unsafe(method(toggleMask:))]
        fn toggle_mask(&self, _sender: &NSMenuItem) {
            update_config(|c| c.mask_secrets = !c.mask_secrets);
        }

        #[unsafe(method(togglePlain:))]
        fn toggle_plain(&self, _sender: &NSMenuItem) {
            update_config(|c| c.paste_plain_by_default = !c.paste_plain_by_default);
        }

        #[unsafe(method(toggleImages:))]
        fn toggle_images(&self, _sender: &NSMenuItem) {
            update_config(|c| c.capture_images = !c.capture_images);
        }

        #[unsafe(method(openConfig:))]
        fn open_config(&self, _sender: &NSMenuItem) {
            let _ = std::process::Command::new("open")
                .arg("-t")
                .arg(store::config_path())
                .spawn();
        }

        #[unsafe(method(reloadConfig:))]
        fn reload_config(&self, _sender: &NSMenuItem) {
            let cfg = store::load_config();
            update_config(move |c| *c = cfg);
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _sender: &NSMenuItem) {
            with_app(|app| {
                if app.config.persist_history {
                    app.history.save();
                }
            });
            let app = NSApplication::sharedApplication(self.mtm());
            app.terminate(None);
        }
    }

    unsafe impl NSObjectProtocol for Controller {}
);

impl Controller {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

// ---------------------------------------------------------------------------
// Behaviour

fn poll_pasteboard() {
    let changed = with_app(|app| unsafe {
        let pb = NSPasteboard::generalPasteboard();
        let count = pb.changeCount();
        if count == app.last_change {
            return false;
        }
        app.last_change = count;

        let concealed = pb.types().is_some_and(|types| {
            let names: Vec<String> = types.iter().map(|t| t.to_string()).collect();
            secret::is_concealed_type(names.iter().map(String::as_str))
        });
        if concealed && app.config.ignore_concealed {
            return false;
        }
        // Text wins when both are present (e.g. rich text that also carries a picture of itself).
        let entry = if let Some(s) = pb.stringForType(NSPasteboardTypeString) {
            read_formatting(&pb, s.to_string())
        } else if app.config.capture_images {
            match read_image(&pb, app.config.max_image_mb * 1024 * 1024) {
                Some(e) => e,
                None => return false,
            }
        } else {
            return false;
        };
        let max = app.config.max_history;
        if app.history.push_flagged(entry, concealed, max) {
            history_changed(app);
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if changed {
        rebuild_status_menu();
    }
}

/// Remove clips older than the configured age (checked at most once a minute).
fn expire_old() {
    let changed = with_app(|app| {
        let now = store::now_secs();
        if now.saturating_sub(app.last_expire_check) < EXPIRE_CHECK_SECS {
            return false;
        }
        app.last_expire_check = now;
        let changed = app.history.expire(app.config.max_age_days, now);
        if changed {
            history_changed(app);
        }
        changed
    })
    .unwrap_or(false);
    if changed {
        rebuild_status_menu();
    }
}

/// Mark (or unmark) the data folder as excluded from Time Machine backups.
fn set_backup_exclusion(exclude: bool) {
    unsafe {
        let path = NSString::from_str(&store::data_dir().to_string_lossy());
        let url = NSURL::fileURLWithPath(&path);
        let value = NSNumber::new_bool(exclude);
        let value: &AnyObject = &value;
        if let Err(e) = url.setResourceValue_forKey_error(Some(value), NSURLIsExcludedFromBackupKey)
        {
            eprintln!("clipcod: could not change backup exclusion: {e:?}");
        }
    }
}

/// Save history and drop image files / thumbnails that fell out of it.
fn history_changed(app: &mut App) {
    if app.config.persist_history {
        app.history.save();
    }
    app.history.gc_images();
    let live: std::collections::HashSet<String> = app
        .history
        .items
        .iter()
        .flat_map(|e| e.files())
        .map(str::to_owned)
        .collect();
    app.thumbs.retain(|k, _| live.contains(k));
}

unsafe fn image_type(kind: ImageKind) -> &'static NSPasteboardType {
    match kind {
        ImageKind::Png => NSPasteboardTypePNG,
        ImageKind::Tiff => NSPasteboardTypeTIFF,
    }
}

/// Formatted copies of text bigger than this are kept as plain text only.
const MAX_FORMATTED_BYTES: usize = 8 * 1024 * 1024;

/// Plain text plus any RTF/HTML version that came with it.
fn read_formatting(pb: &NSPasteboard, text: String) -> Entry {
    let grab = |ty: &NSPasteboardType, ext: &str| -> Option<String> {
        let data = unsafe { pb.dataForType(ty) }?;
        if data.length() == 0 || data.length() > MAX_FORMATTED_BYTES {
            return None;
        }
        store::store_blob(&data.to_vec(), ext)
    };
    let rtf = grab(unsafe { NSPasteboardTypeRTF }, "rtf");
    let html = grab(unsafe { NSPasteboardTypeHTML }, "html");
    if rtf.is_none() && html.is_none() {
        Entry::Text(text)
    } else {
        Entry::Rich(store::RichEntry { text, rtf, html })
    }
}

/// Read a PNG or TIFF image from the pasteboard and store it on disk.
fn read_image(pb: &NSPasteboard, max_bytes: usize) -> Option<Entry> {
    unsafe {
        for kind in [ImageKind::Png, ImageKind::Tiff] {
            let Some(data) = pb.dataForType(image_type(kind)) else {
                continue;
            };
            if data.length() == 0 || data.length() > max_bytes {
                return None;
            }
            let (w, h) = match NSBitmapImageRep::imageRepWithData(&data) {
                Some(rep) => (rep.pixelsWide() as usize, rep.pixelsHigh() as usize),
                None => continue, // not decodable, try the next type
            };
            let bytes = data.to_vec();
            return store::store_image(&bytes, kind, w, h).map(Entry::Image);
        }
    }
    None
}

fn thumbnail(app: &mut App, img: &store::ImageEntry) -> Option<Retained<NSImage>> {
    if let Some(t) = app.thumbs.get(&img.file) {
        return Some(t.clone());
    }
    let bytes = std::fs::read(img.path()).ok()?;
    unsafe {
        let data = NSData::with_bytes(&bytes);
        let image = NSImage::initWithData(NSImage::alloc(), &data)?;
        let (w, h) = (img.width.max(1) as f64, img.height.max(1) as f64);
        let scale = (THUMB_W / w).min(THUMB_H / h).min(1.0);
        image.setSize(NSSize::new((w * scale).max(1.0), (h * scale).max(1.0)));
        app.thumbs.insert(img.file.clone(), image.clone());
        Some(image)
    }
}

fn ensure_thumbs(app: &mut App) {
    let images: Vec<store::ImageEntry> = app
        .history
        .items
        .iter()
        .filter_map(|e| match e {
            Entry::Image(i) => Some(i.clone()),
            _ => None,
        })
        .collect();
    for img in images {
        thumbnail(app, &img);
    }
}

fn poll_hotkey() {
    let my_id = with_app(|a| a.hotkey.map(|h| h.id())).flatten();
    let mut fire = false;
    while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
        if Some(ev.id) == my_id && ev.state == HotKeyState::Pressed {
            fire = true;
        }
    }
    if fire {
        show_popup();
    }
}

fn show_popup() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let menu = with_app(|app| {
        app.prev_app = unsafe { NSWorkspace::sharedWorkspace().frontmostApplication() };
        ensure_thumbs(app);
        build_menu(app, mtm)
    });
    let Some(menu) = menu else { return };
    unsafe {
        let at = NSEvent::mouseLocation();
        // No app activation: the frontmost app keeps focus, so Cmd+V lands there.
        menu.popUpMenuPositioningItem_atLocation_inView(None, at, None);
    }
}

/// `alternate`: the user held ⌥, so use the opposite of the default paste style.
fn pick_item(index: usize, alternate: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let paste = with_app(|app| {
        let Some(entry) = app.history.items.get(index).cloned() else {
            return false;
        };
        let concealed = app.history.is_concealed(index);
        let hidden = mask_reason(app, index).is_some();
        unsafe {
            let pb = NSPasteboard::generalPasteboard();
            let ok = match &entry {
                Entry::Text(text) => {
                    pb.clearContents();
                    pb.setString_forType(&NSString::from_str(text), NSPasteboardTypeString)
                }
                Entry::Rich(rich) => {
                    let formatted = app.config.paste_plain_by_default == alternate;
                    pb.clearContents();
                    let ok = pb
                        .setString_forType(&NSString::from_str(&rich.text), NSPasteboardTypeString);
                    if formatted {
                        for (path, ty) in [
                            (rich.rtf_path(), NSPasteboardTypeRTF),
                            (rich.html_path(), NSPasteboardTypeHTML),
                        ] {
                            if let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) {
                                pb.setData_forType(Some(&NSData::with_bytes(&bytes)), ty);
                            }
                        }
                    }
                    ok
                }
                Entry::Image(img) => match std::fs::read(img.path()) {
                    Ok(bytes) => {
                        pb.clearContents();
                        pb.setData_forType(Some(&NSData::with_bytes(&bytes)), image_type(img.kind))
                    }
                    Err(e) => {
                        eprintln!("clipcod: image file missing: {e}");
                        false
                    }
                },
            };
            if ok && hidden {
                // Ask other clipboard tools not to record it (nspasteboard.org convention).
                pb.setData_forType(
                    Some(&NSData::new()),
                    &NSString::from_str(secret::CONCEALED_TYPE),
                );
            }
            app.last_change = pb.changeCount();
            if !ok {
                return false;
            }
        }
        let max = app.config.max_history;
        app.history.push_flagged(entry, concealed, max);
        history_changed(app);
        if let Some(prev) = app.prev_app.take() {
            unsafe {
                #[allow(deprecated)]
                prev.activateWithOptions(
                    objc2_app_kit::NSApplicationActivationOptions::ActivateIgnoringOtherApps,
                );
            }
        }
        app.config.paste_on_select
    })
    .unwrap_or(false);

    rebuild_status_menu();

    if paste {
        if unsafe { AXIsProcessTrusted() } {
            // Give the menu time to close and focus to settle before sending Cmd+V.
            with_app(|app| unsafe {
                let target: &AnyObject = &app.controller;
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    0.12,
                    target,
                    sel!(doPaste:),
                    None,
                    false,
                );
            });
        } else {
            ask_for_accessibility();
        }
    }
    let _ = mtm;
}

fn update_config(f: impl FnOnce(&mut Config)) {
    with_app(|app| {
        let old_hotkey = app.config.hotkey.clone();
        let old_persist = app.config.persist_history;
        f(&mut app.config);
        app.config.sanitize();
        app.history.truncate(app.config.max_history);
        history_changed(app);
        if !app.config.persist_history && old_persist {
            History::delete_file();
        }
        store::save_config(&app.config);
        if app.config.hotkey != old_hotkey {
            register_hotkey(app);
        }
    });
    rebuild_status_menu();
}

fn register_hotkey(app: &mut App) {
    app.hotkey_error = None;
    let Some(manager) = app.hotkey_manager.as_ref() else {
        app.hotkey_error = Some("hotkey system unavailable".into());
        return;
    };
    if let Some(old) = app.hotkey.take() {
        let _ = manager.unregister(old);
    }
    match HotKey::from_str(&app.config.hotkey) {
        Ok(hk) => match manager.register(hk) {
            Ok(()) => app.hotkey = Some(hk),
            Err(e) => app.hotkey_error = Some(format!("{}: {e}", app.config.hotkey)),
        },
        Err(e) => app.hotkey_error = Some(format!("bad hotkey \"{}\": {e}", app.config.hotkey)),
    }
    if let Some(e) = &app.hotkey_error {
        eprintln!("clipcod: {e}");
    }
}

// ---------------------------------------------------------------------------
// Menu construction

fn item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<Sel>,
    key: &str,
    target: &Controller,
) -> Retained<NSMenuItem> {
    unsafe {
        let it = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        );
        if action.is_some() {
            let t: &AnyObject = target;
            it.setTarget(Some(t));
        } else {
            it.setEnabled(false);
        }
        it
    }
}

/// Why entry `index` should be hidden in the menu, if it should.
fn mask_reason(app: &App, index: usize) -> Option<secret::Reason> {
    if !app.config.mask_secrets {
        return None;
    }
    let text = app.history.items.get(index)?.text()?;
    if app.history.is_concealed(index) {
        return Some(secret::Reason::Concealed);
    }
    secret::looks_secret(text)
}

/// The menu title of entry `index`: its text, or bullets if it is hidden.
fn entry_title(app: &App, index: usize, hidden: Option<secret::Reason>) -> String {
    if let Some(reason) = hidden {
        return format!("{MASK}  {}", reason.label());
    }
    match &app.history.items[index] {
        Entry::Text(text) => store::menu_title(text, app.config.title_length),
        Entry::Rich(r) => store::menu_title(&r.text, app.config.title_length),
        Entry::Image(img) => store::image_title(img),
    }
}

fn history_item(
    mtm: MainThreadMarker,
    app: &App,
    index: usize,
    key: &str,
    hidden: Option<secret::Reason>,
) -> Retained<NSMenuItem> {
    let entry = &app.history.items[index];
    let title = entry_title(app, index, hidden);
    let it = item(mtm, &title, Some(sel!(pick:)), key, &app.controller);
    if hidden.is_none() {
        text_tooltip_and_image(app, entry, &it);
    }
    unsafe {
        it.setTag(index as isize);
        // Explicit so the ⌘/⌥/⌃ alternates below are told apart by modifier alone.
        it.setKeyEquivalentModifierMask(NSEventModifierFlags::empty());
    }
    it
}

fn text_tooltip_and_image(app: &App, entry: &Entry, it: &NSMenuItem) {
    unsafe {
        match entry {
            Entry::Image(img) => {
                if let Some(thumb) = app.thumbs.get(&img.file) {
                    it.setImage(Some(thumb));
                }
            }
            _ => {
                let text = entry.text().unwrap_or_default();
                if text.chars().count() > app.config.title_length || text.contains('\n') {
                    let preview: String = text.chars().take(1000).collect();
                    it.setToolTip(Some(&NSString::from_str(&preview)));
                }
            }
        }
    }
}

/// Add the entry, plus alternates shown while a modifier is held: ⌘ deletes it, ⌥ pastes
/// with the other formatting choice, ⌃ reveals a hidden entry.
fn add_history_item(menu: &NSMenu, mtm: MainThreadMarker, app: &App, index: usize, key: &str) {
    let hidden = mask_reason(app, index);
    let main = history_item(mtm, app, index, key, hidden);
    unsafe { menu.addItem(&main) };

    // ⌘ alternate: delete this entry.
    let entry = &app.history.items[index];
    let name = entry_title(app, index, hidden);
    let del = item(
        mtm,
        &format!("Delete: {name}"),
        Some(sel!(deleteItem:)),
        key,
        &app.controller,
    );
    unsafe {
        del.setTag(index as isize);
        del.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
        del.setAlternate(true);
        menu.addItem(&del);
    }

    if let Entry::Rich(_) = entry {
        let suffix = if app.config.paste_plain_by_default {
            "  (with formatting)"
        } else {
            "  (plain text)"
        };
        let title = format!("{name}{suffix}");
        let alt = item(mtm, &title, Some(sel!(pickAlt:)), key, &app.controller);
        if hidden.is_none() {
            text_tooltip_and_image(app, entry, &alt);
        }
        unsafe {
            alt.setTag(index as isize);
            alt.setKeyEquivalentModifierMask(NSEventModifierFlags::Option);
            alt.setAlternate(true);
            menu.addItem(&alt);
        }
    }

    // ⌃ alternate of a hidden entry: the real text; picking it pastes as usual.
    if hidden.is_some() {
        let reveal = history_item(mtm, app, index, key, None);
        unsafe {
            reveal.setKeyEquivalentModifierMask(NSEventModifierFlags::Control);
            reveal.setAlternate(true);
            menu.addItem(&reveal);
        }
    }
}

fn choice_menu<T: PartialEq>(
    mtm: MainThreadMarker,
    app: &App,
    title: &str,
    choices: &[T],
    current: &T,
    label: impl Fn(&T) -> String,
    action: Sel,
) -> Retained<NSMenuItem> {
    let parent = item(mtm, title, None, "", &app.controller);
    unsafe {
        parent.setEnabled(true);
        let sub = NSMenu::new(mtm);
        sub.setAutoenablesItems(false);
        for (i, c) in choices.iter().enumerate() {
            let it = item(mtm, &label(c), Some(action), "", &app.controller);
            it.setTag(i as isize);
            if c == current {
                it.setState(1);
            }
            sub.addItem(&it);
        }
        parent.setSubmenu(Some(&sub));
    }
    parent
}

fn toggle_item(
    mtm: MainThreadMarker,
    app: &App,
    title: &str,
    on: bool,
    action: Sel,
) -> Retained<NSMenuItem> {
    let it = item(mtm, title, Some(action), "", &app.controller);
    unsafe { it.setState(if on { 1 } else { 0 }) };
    it
}

fn build_menu(app: &App, mtm: MainThreadMarker) -> Retained<NSMenu> {
    let ctrl = &app.controller;
    unsafe {
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);

        let n = app.history.items.len();
        if n == 0 {
            menu.addItem(&item(mtm, "No history yet", None, "", ctrl));
        } else {
            menu.addItem(&item(mtm, "History", None, "", ctrl));
            let inline = app.config.inline_items.min(n);
            for i in 0..inline {
                let key = match i {
                    0..=8 => (i + 1).to_string(),
                    9 => "0".to_string(),
                    _ => String::new(),
                };
                add_history_item(&menu, mtm, app, i, &key);
            }
            let fs = app.config.folder_size;
            let mut start = inline;
            while start < n {
                let end = (start + fs).min(n);
                let folder = item(mtm, &format!("{} – {}", start + 1, end), None, "", ctrl);
                folder.setEnabled(true);
                let sub = NSMenu::new(mtm);
                sub.setAutoenablesItems(false);
                for i in start..end {
                    add_history_item(&sub, mtm, app, i, "");
                }
                folder.setSubmenu(Some(&sub));
                menu.addItem(&folder);
                start = end;
            }
        }

        if n > 0 {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            if app
                .history
                .items
                .iter()
                .any(|e| matches!(e, Entry::Rich(_)))
            {
                let hint = if app.config.paste_plain_by_default {
                    "Hold ⌥ to paste with formatting"
                } else {
                    "Hold ⌥ to paste as plain text"
                };
                menu.addItem(&item(mtm, hint, None, "", ctrl));
            }
            if (0..n).any(|i| mask_reason(app, i).is_some()) {
                menu.addItem(&item(
                    mtm,
                    "Hold ⌃ to reveal hidden entries",
                    None,
                    "",
                    ctrl,
                ));
            }
            menu.addItem(&item(mtm, "Hold ⌘ to delete an entry", None, "", ctrl));
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let clear = item(mtm, "Clear History", Some(sel!(clearHistory:)), "", ctrl);
        clear.setEnabled(n > 0);
        menu.addItem(&clear);

        // Preferences submenu
        let prefs = item(mtm, "Preferences", None, "", ctrl);
        prefs.setEnabled(true);
        let pm = NSMenu::new(mtm);
        pm.setAutoenablesItems(false);
        let cfg = &app.config;
        pm.addItem(&choice_menu(
            mtm,
            app,
            "History Size",
            HISTORY_SIZES,
            &cfg.max_history,
            |n| format!("{n} items"),
            sel!(setMaxHistory:),
        ));
        pm.addItem(&choice_menu(
            mtm,
            app,
            "Items Shown Inline",
            INLINE_SIZES,
            &cfg.inline_items,
            |n| format!("{n}"),
            sel!(setInline:),
        ));
        pm.addItem(&choice_menu(
            mtm,
            app,
            "Delete Clips After",
            AGE_CHOICES,
            &cfg.max_age_days,
            |d| match d {
                0 => "Never".to_string(),
                1 => "1 day".to_string(),
                d => format!("{d} days"),
            },
            sel!(setMaxAge:),
        ));
        let hk_keys: Vec<&str> = HOTKEYS.iter().map(|h| h.0).collect();
        let hk_title = match &app.hotkey_error {
            Some(_) => "Hotkey (not registered!)".to_string(),
            None => match HOTKEYS.iter().find(|h| h.0 == cfg.hotkey) {
                Some((_, label)) => format!("Hotkey: {label}"),
                None => format!("Hotkey: {}", cfg.hotkey),
            },
        };
        pm.addItem(&choice_menu(
            mtm,
            app,
            &hk_title,
            &hk_keys,
            &cfg.hotkey.as_str(),
            |k| {
                HOTKEYS
                    .iter()
                    .find(|h| h.0 == *k)
                    .map(|h| h.1)
                    .unwrap_or(k)
                    .to_string()
            },
            sel!(setHotkey:),
        ));
        pm.addItem(&NSMenuItem::separatorItem(mtm));
        pm.addItem(&toggle_item(
            mtm,
            app,
            "Paste After Selecting",
            cfg.paste_on_select,
            sel!(togglePaste:),
        ));
        pm.addItem(&toggle_item(
            mtm,
            app,
            "Paste as Plain Text (hold ⌥ for formatting)",
            cfg.paste_plain_by_default,
            sel!(togglePlain:),
        ));
        pm.addItem(&toggle_item(
            mtm,
            app,
            "Keep Images",
            cfg.capture_images,
            sel!(toggleImages:),
        ));
        pm.addItem(&toggle_item(
            mtm,
            app,
            "Remember History After Quit",
            cfg.persist_history,
            sel!(togglePersist:),
        ));
        pm.addItem(&toggle_item(
            mtm,
            app,
            "Ignore Passwords (Concealed Items)",
            cfg.ignore_concealed,
            sel!(toggleConcealed:),
        ));
        pm.addItem(&toggle_item(
            mtm,
            app,
            "Mask Passwords and API Keys (hold ⌃ to reveal)",
            cfg.mask_secrets,
            sel!(toggleMask:),
        ));
        pm.addItem(&toggle_item(
            mtm,
            app,
            "Keep History Out of Time Machine",
            cfg.exclude_from_backups,
            sel!(toggleBackup:),
        ));
        pm.addItem(&NSMenuItem::separatorItem(mtm));
        pm.addItem(&item(
            mtm,
            "Open Config File…",
            Some(sel!(openConfig:)),
            "",
            ctrl,
        ));
        pm.addItem(&item(
            mtm,
            "Reload Config File",
            Some(sel!(reloadConfig:)),
            "",
            ctrl,
        ));
        prefs.setSubmenu(Some(&pm));
        menu.addItem(&prefs);

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&item(mtm, "Quit Clipcod", Some(sel!(quit:)), "q", ctrl));
        menu
    }
}

fn rebuild_status_menu() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    with_app(|app| {
        ensure_thumbs(app);
        let menu = build_menu(app, mtm);
        unsafe { app.status_item.setMenu(Some(&menu)) };
    });
}

// ---------------------------------------------------------------------------

fn main() {
    let mtm = MainThreadMarker::new().expect("must run on the main thread");
    let nsapp = NSApplication::sharedApplication(mtm);
    nsapp.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    store::secure_dirs();
    let config = store::load_config();
    if config.exclude_from_backups {
        set_backup_exclusion(true);
    }
    let history = if config.persist_history {
        History::load()
    } else {
        History::default()
    };

    let controller = Controller::new(mtm);
    let status_item = unsafe {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.0);
        if let Some(button) = item.button(mtm) {
            let img = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str("doc.on.clipboard"),
                Some(&NSString::from_str("Clipcod")),
            );
            match img {
                Some(img) => {
                    img.setTemplate(true);
                    button.setImage(Some(&img));
                }
                None => button.setTitle(&NSString::from_str("Clip")),
            }
            button.setToolTip(Some(&NSString::from_str("Clipcod")));
        }
        item
    };

    let last_change = unsafe { NSPasteboard::generalPasteboard().changeCount() };
    let hotkey_manager = match GlobalHotKeyManager::new() {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("clipcod: global hotkeys unavailable: {e}");
            None
        }
    };

    let mut app = App {
        config,
        history,
        status_item,
        controller,
        last_change,
        hotkey_manager,
        hotkey: None,
        hotkey_error: None,
        prev_app: None,
        thumbs: HashMap::new(),
        last_expire_check: 0,
    };
    register_hotkey(&mut app);
    let wants_paste = app.config.paste_on_select;
    APP.with(|cell| *cell.borrow_mut() = Some(app));

    // Capture whatever is on the clipboard right now as the first entry.
    with_app(|a| a.last_change = -1);
    expire_old();
    poll_pasteboard();
    rebuild_status_menu();

    with_app(|app| unsafe {
        let target: &AnyObject = &app.controller;
        NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            POLL_INTERVAL,
            target,
            sel!(tick:),
            None,
            true,
        );
    });

    if wants_paste && unsafe { !AXIsProcessTrusted() } {
        ask_for_accessibility();
    }

    nsapp.run();
}
