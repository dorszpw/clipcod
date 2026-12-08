//! Config and history persistence. Everything lives in
//! ~/Library/Application Support/Clipcod/: config.json, history.json and images/.

use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::PathBuf;

/// Text items larger than this are not kept in history (keeps the file and menu snappy).
pub const MAX_ITEM_BYTES: usize = 512 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// How many clipboard entries to remember.
    pub max_history: usize,
    /// How many entries appear directly in the menu; the rest go into folders.
    pub inline_items: usize,
    /// How many entries each folder holds.
    pub folder_size: usize,
    /// Max characters shown per menu title.
    pub title_length: usize,
    /// Global hotkey, e.g. "cmd+shift+v", "ctrl+alt+KeyC".
    pub hotkey: String,
    /// After picking an entry, send Cmd+V to the frontmost app.
    pub paste_on_select: bool,
    /// Remember history across restarts.
    pub persist_history: bool,
    /// Skip clipboard contents that password managers mark as concealed/transient.
    pub ignore_concealed: bool,
    /// Keep copied images (screenshots, images from browsers etc.) in history.
    pub capture_images: bool,
    /// Images larger than this (in MB of PNG/TIFF data) are skipped.
    pub max_image_mb: usize,
    /// Picking an entry pastes plain text; hold Option to paste with formatting.
    /// When false it is the other way round.
    pub paste_plain_by_default: bool,
    /// Delete clips older than this many days. 0 keeps them until they are pushed out.
    pub max_age_days: u32,
    /// Keep the Clipcod data folder out of Time Machine backups.
    pub exclude_from_backups: bool,
    /// Show entries that look like passwords or API keys as bullets in the menu.
    pub mask_secrets: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            max_history: 50,
            inline_items: 10,
            folder_size: 10,
            title_length: 45,
            hotkey: "cmd+shift+v".into(),
            paste_on_select: true,
            persist_history: true,
            ignore_concealed: true,
            capture_images: true,
            max_image_mb: 20,
            paste_plain_by_default: true,
            max_age_days: 7,
            exclude_from_backups: true,
            mask_secrets: true,
        }
    }
}

impl Config {
    pub fn sanitize(&mut self) {
        self.max_history = self.max_history.clamp(1, 5000);
        self.inline_items = self.inline_items.clamp(0, 100);
        self.folder_size = self.folder_size.clamp(1, 100);
        self.title_length = self.title_length.clamp(5, 200);
        self.max_image_mb = self.max_image_mb.clamp(1, 500);
        self.max_age_days = self.max_age_days.min(3650);
    }
}

pub fn data_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Library/Application Support/Clipcod")
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

fn history_path() -> PathBuf {
    data_dir().join("history.json")
}

pub fn images_dir() -> PathBuf {
    data_dir().join("images")
}

/// Create the data folders if needed and make them readable by the current user only.
pub fn secure_dirs() {
    use std::os::unix::fs::PermissionsExt;
    for dir in [data_dir(), images_dir()] {
        if fs::create_dir_all(&dir).is_ok() {
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn write_private(path: &PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        if !dir.exists() {
            fs::create_dir_all(dir)?;
            secure_dirs();
        }
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

pub fn load_config() -> Config {
    let mut cfg = fs::read(config_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Config>(&b).ok())
        .unwrap_or_default();
    cfg.sanitize();
    // Write back so new keys show up in the file.
    save_config(&cfg);
    cfg
}

pub fn save_config(cfg: &Config) {
    if let Ok(json) = serde_json::to_vec_pretty(cfg) {
        if let Err(e) = write_private(&config_path(), &json) {
            eprintln!("clipcod: could not save config: {e}");
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ImageKind {
    Png,
    Tiff,
}

impl ImageKind {
    pub fn ext(self) -> &'static str {
        match self {
            ImageKind::Png => "png",
            ImageKind::Tiff => "tiff",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ImageEntry {
    /// File name inside images/ (content hash + extension).
    pub file: String,
    pub kind: ImageKind,
    pub width: usize,
    pub height: usize,
    pub bytes: usize,
}

impl ImageEntry {
    pub fn path(&self) -> PathBuf {
        images_dir().join(&self.file)
    }
}

/// Text that was copied with formatting. The formatted versions live as files in images/.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RichEntry {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtf: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
}

impl RichEntry {
    pub fn rtf_path(&self) -> Option<PathBuf> {
        self.rtf.as_ref().map(|f| images_dir().join(f))
    }
    pub fn html_path(&self) -> Option<PathBuf> {
        self.html.as_ref().map(|f| images_dir().join(f))
    }
}

/// A history entry. Untagged so old history files (plain strings) still load.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum Entry {
    Text(String),
    Rich(RichEntry),
    Image(ImageEntry),
}

impl Entry {
    /// The plain text of a text entry (formatted or not).
    pub fn text(&self) -> Option<&str> {
        match self {
            Entry::Text(t) => Some(t),
            Entry::Rich(r) => Some(&r.text),
            Entry::Image(_) => None,
        }
    }

    /// Files in images/ that this entry needs.
    pub fn files(&self) -> Vec<&str> {
        match self {
            Entry::Text(_) => vec![],
            Entry::Rich(r) => r
                .rtf
                .iter()
                .chain(r.html.iter())
                .map(|s| s.as_str())
                .collect(),
            Entry::Image(i) => vec![i.file.as_str()],
        }
    }
}

/// Store an arbitrary blob (formatted text) under a content-hash name; returns the file name.
pub fn store_blob(data: &[u8], ext: &str) -> Option<String> {
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    let file = format!("{:016x}-{}.{ext}", h.finish(), data.len());
    let path = images_dir().join(&file);
    if !path.exists() {
        if let Err(e) = write_private(&path, data) {
            eprintln!("clipcod: could not save formatted text: {e}");
            return None;
        }
    }
    Some(file)
}

/// Write image bytes to images/ under a content-hash name and return the entry.
pub fn store_image(
    data: &[u8],
    kind: ImageKind,
    width: usize,
    height: usize,
) -> Option<ImageEntry> {
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    let file = format!("{:016x}-{}.{}", h.finish(), data.len(), kind.ext());
    let entry = ImageEntry {
        file,
        kind,
        width,
        height,
        bytes: data.len(),
    };
    let path = entry.path();
    if !path.exists() {
        if let Err(e) = write_private(&path, data) {
            eprintln!("clipcod: could not save image: {e}");
            return None;
        }
    }
    Some(entry)
}

#[derive(Serialize, Deserialize, Default)]
struct HistoryFile {
    items: Vec<Entry>,
    /// When each item was copied (unix seconds), same order as `items`.
    /// Missing in files from older versions; those items count as copied at load time.
    #[serde(default)]
    added: Vec<u64>,
    /// Whether the app that copied each item marked it as concealed (a password manager).
    /// Missing in files from older versions; those items count as not concealed.
    #[serde(default)]
    concealed: Vec<bool>,
}

/// Clipboard history, newest first, without duplicates.
/// `added[i]` is when `items[i]` was copied and `concealed[i]` whether it came marked as
/// concealed; only `History` methods change any of them.
#[derive(Default)]
pub struct History {
    pub items: Vec<Entry>,
    added: Vec<u64>,
    concealed: Vec<bool>,
}

impl History {
    pub fn load() -> History {
        let file = fs::read(history_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<HistoryFile>(&b).ok())
            .unwrap_or_default();
        let now = now_secs();
        let mut items = file.items;
        let mut added = file.added;
        added.resize(items.len(), now);
        let mut concealed = file.concealed;
        concealed.resize(items.len(), false);
        // Drop image entries whose file has gone missing.
        let keep: Vec<bool> = items
            .iter()
            .map(|e| match e {
                Entry::Image(img) => img.path().exists(),
                _ => true,
            })
            .collect();
        let (mut i, mut j, mut k) = (0, 0, 0);
        items.retain(|_| {
            i += 1;
            keep[i - 1]
        });
        added.retain(|_| {
            j += 1;
            keep[j - 1]
        });
        concealed.retain(|_| {
            k += 1;
            keep[k - 1]
        });
        // Drop formatted versions whose file has gone missing (plain text survives).
        for e in items.iter_mut() {
            if let Entry::Rich(r) = e {
                if r.rtf_path().is_some_and(|p| !p.exists()) {
                    r.rtf = None;
                }
                if r.html_path().is_some_and(|p| !p.exists()) {
                    r.html = None;
                }
                if r.rtf.is_none() && r.html.is_none() {
                    *e = Entry::Text(std::mem::take(&mut r.text));
                }
            }
        }
        History {
            items,
            added,
            concealed,
        }
    }

    pub fn save(&self) {
        let file = HistoryFile {
            items: self.items.clone(),
            added: self.added.clone(),
            concealed: self.concealed.clone(),
        };
        if let Ok(json) = serde_json::to_vec(&file) {
            if let Err(e) = write_private(&history_path(), &json) {
                eprintln!("clipcod: could not save history: {e}");
            }
        }
    }

    pub fn delete_file() {
        let _ = fs::remove_file(history_path());
    }

    /// Put `entry` on top. Returns true if history changed.
    #[cfg(test)]
    pub fn push(&mut self, entry: Entry, max: usize) -> bool {
        self.push_flagged(entry, false, max)
    }

    /// Put `entry` on top, remembering whether it came marked as concealed. An entry that
    /// was concealed once stays concealed when the same text is copied again.
    pub fn push_flagged(&mut self, entry: Entry, concealed: bool, max: usize) -> bool {
        if let Some(t) = entry.text() {
            if t.is_empty() || t.len() > MAX_ITEM_BYTES {
                return false;
            }
        }
        if self.items.first() == Some(&entry) {
            // Copied again: it counts as fresh for expiry.
            self.added[0] = now_secs();
            if concealed && !self.concealed[0] {
                self.concealed[0] = true;
                return true;
            }
            return false;
        }
        // Same text copied again (with or without formatting) replaces the old entry.
        let new_text = entry.text().map(str::to_owned);
        let mut was_concealed = false;
        self.retain(|e, _, c| {
            let keep = match (&new_text, e.text()) {
                (Some(n), Some(t)) => n != t,
                _ => e != &entry,
            };
            was_concealed |= !keep && c;
            keep
        });
        self.items.insert(0, entry);
        self.added.insert(0, now_secs());
        self.concealed.insert(0, concealed || was_concealed);
        self.truncate(max);
        true
    }

    /// Did the app that copied entry `index` mark it as concealed?
    pub fn is_concealed(&self, index: usize) -> bool {
        self.concealed.get(index).copied().unwrap_or(false)
    }

    fn retain(&mut self, mut keep: impl FnMut(&Entry, u64, bool) -> bool) {
        let flags: Vec<bool> = self
            .items
            .iter()
            .zip(&self.added)
            .zip(&self.concealed)
            .map(|((e, &t), &c)| keep(e, t, c))
            .collect();
        let mut i = 0;
        self.items.retain(|_| {
            i += 1;
            flags[i - 1]
        });
        let mut j = 0;
        self.added.retain(|_| {
            j += 1;
            flags[j - 1]
        });
        let mut k = 0;
        self.concealed.retain(|_| {
            k += 1;
            flags[k - 1]
        });
    }

    pub fn truncate(&mut self, max: usize) {
        self.items.truncate(max);
        self.added.truncate(max);
        self.concealed.truncate(max);
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.added.clear();
        self.concealed.clear();
    }

    /// Remove one entry. Returns true if it existed.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.items.len() {
            return false;
        }
        self.items.remove(index);
        self.added.remove(index);
        self.concealed.remove(index);
        true
    }

    /// Drop entries copied more than `days` days before `now`. Returns true if any went.
    pub fn expire(&mut self, days: u32, now: u64) -> bool {
        if days == 0 {
            return false;
        }
        let cutoff = now.saturating_sub(days as u64 * 86_400);
        let before = self.items.len();
        self.retain(|_, t, _| t >= cutoff);
        self.items.len() != before
    }

    /// Delete image files no longer referenced by history.
    pub fn gc_images(&self) {
        let keep: HashSet<&str> = self.items.iter().flat_map(|e| e.files()).collect();
        if let Ok(dir) = fs::read_dir(images_dir()) {
            for f in dir.flatten() {
                let name = f.file_name();
                if !keep.contains(name.to_string_lossy().as_ref()) {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
    }
}

/// One-line, length-limited menu title for a text entry.
pub fn menu_title(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    let mut count = 0;
    for c in text.trim().chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        if c == ' ' {
            if prev_space {
                continue;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
        if count == max_chars {
            out.push('…');
            return out;
        }
        out.push(c);
        count += 1;
    }
    if out.is_empty() {
        "(whitespace)".into()
    } else {
        out
    }
}

pub fn image_title(img: &ImageEntry) -> String {
    let size = if img.bytes >= 1024 * 1024 {
        format!("{:.1} MB", img.bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", img.bytes.div_ceil(1024))
    };
    format!("Image {}×{} ({size})", img.width, img.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Entry {
        Entry::Text(s.into())
    }

    #[test]
    fn push_dedups_and_caps() {
        let mut h = History::default();
        assert!(h.push(t("a"), 3));
        assert!(h.push(t("b"), 3));
        assert!(!h.push(t("b"), 3));
        assert!(h.push(t("a"), 3));
        assert_eq!(h.items, vec![t("a"), t("b")]);
        h.push(t("c"), 3);
        h.push(t("d"), 3);
        assert_eq!(h.items, vec![t("d"), t("c"), t("a")]);
        assert!(!h.push(t(""), 3));
    }

    #[test]
    fn old_history_format_loads() {
        let old = r#"{"items":["one","two"]}"#;
        let f: HistoryFile = serde_json::from_str(old).unwrap();
        assert_eq!(f.items, vec![t("one"), t("two")]);
        let img = Entry::Image(ImageEntry {
            file: "x.png".into(),
            kind: ImageKind::Png,
            width: 2,
            height: 3,
            bytes: 10,
        });
        let json = serde_json::to_string(&HistoryFile {
            items: vec![t("a"), img.clone()],
            added: vec![],
            concealed: vec![],
        })
        .unwrap();
        let back: HistoryFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.items, vec![t("a"), img]);

        let rich = Entry::Rich(RichEntry {
            text: "b".into(),
            rtf: Some("r.rtf".into()),
            html: None,
        });
        let json = serde_json::to_string(&HistoryFile {
            items: vec![rich.clone()],
            added: vec![],
            concealed: vec![],
        })
        .unwrap();
        let back: HistoryFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.items, vec![rich]);
    }

    #[test]
    fn same_text_replaces_formatted_or_plain() {
        let mut h = History::default();
        let rich = Entry::Rich(RichEntry {
            text: "a".into(),
            rtf: Some("r.rtf".into()),
            html: None,
        });
        h.push(t("a"), 5);
        h.push(t("b"), 5);
        assert!(h.push(rich.clone(), 5));
        assert_eq!(h.items, vec![rich, t("b")]);
    }

    #[test]
    fn expire_and_remove_keep_times_in_step() {
        let mut h = History::default();
        h.push(t("old"), 10);
        h.push(t("new"), 10);
        h.added[1] = 1_000; // "old" copied long ago
        let now = 100 * 86_400;
        assert!(h.expire(7, now));
        assert_eq!(h.items, vec![t("new")]);
        assert_eq!(h.added.len(), 1);
        assert!(!h.expire(0, now));
        h.push(t("x"), 10);
        assert!(h.remove(1));
        assert_eq!(h.items, vec![t("x")]);
        assert_eq!(h.added.len(), 1);
        assert!(!h.remove(5));
    }

    #[test]
    fn old_file_without_times_loads() {
        let f: HistoryFile = serde_json::from_str(r#"{"items":["a"]}"#).unwrap();
        assert!(f.added.is_empty());
        assert!(f.concealed.is_empty());
    }

    #[test]
    fn concealed_flag_follows_its_entry() {
        let mut h = History::default();
        h.push(t("a"), 10);
        h.push_flagged(t("secret"), true, 10);
        h.push(t("b"), 10);
        assert!(!h.is_concealed(0));
        assert!(h.is_concealed(1));
        assert!(!h.is_concealed(2));
        // Copied again without the flag (e.g. picked from the menu): stays concealed.
        assert!(h.push(t("secret"), 10));
        assert_eq!(h.items[0], t("secret"));
        assert!(h.is_concealed(0));
        assert!(!h.is_concealed(1));
        // Re-copied on top with the flag marks a plain entry.
        assert!(h.push_flagged(t("secret2"), false, 10));
        assert!(h.push_flagged(t("secret2"), true, 10));
        assert!(h.is_concealed(0));
        assert!(h.remove(0));
        assert!(h.is_concealed(0));
        h.truncate(1);
        assert!(h.is_concealed(0));
        assert!(!h.is_concealed(5));

        let json = serde_json::to_string(&HistoryFile {
            items: h.items.clone(),
            added: h.added.clone(),
            concealed: h.concealed.clone(),
        })
        .unwrap();
        let back: HistoryFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.concealed, vec![true]);
    }

    #[test]
    fn partial_config_gets_defaults_and_is_clamped() {
        let mut c: Config =
            serde_json::from_str(r#"{"max_history": 0, "title_length": 1000}"#).unwrap();
        c.sanitize();
        assert_eq!(c.max_history, 1);
        assert_eq!(c.title_length, 200);
        assert_eq!(c.hotkey, "cmd+shift+v");
        assert_eq!(c.max_age_days, 7);
        assert!(c.paste_plain_by_default);
        assert!(c.mask_secrets);
    }

    #[test]
    fn image_titles() {
        let mut img = ImageEntry {
            file: "x.png".into(),
            kind: ImageKind::Png,
            width: 640,
            height: 480,
            bytes: 1500,
        };
        assert_eq!(image_title(&img), "Image 640×480 (2 KB)");
        img.bytes = 3 * 1024 * 1024 / 2;
        assert_eq!(image_title(&img), "Image 640×480 (1.5 MB)");
    }

    #[test]
    fn titles_count_characters_not_bytes() {
        assert_eq!(menu_title("zażółć gęślą", 6), "zażółć…");
    }

    #[test]
    fn titles() {
        assert_eq!(menu_title("  hello\n\n  world  ", 50), "hello world");
        assert_eq!(menu_title("abcdef", 3), "abc…");
        assert_eq!(menu_title(" \n\t", 10), "(whitespace)");
    }
}
