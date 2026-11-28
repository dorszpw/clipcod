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

fn write_private(path: &PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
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

/// A history entry. Untagged so old history files (plain strings) still load.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum Entry {
    Text(String),
    Image(ImageEntry),
}

/// Write image bytes to images/ under a content-hash name and return the entry.
pub fn store_image(data: &[u8], kind: ImageKind, width: usize, height: usize) -> Option<ImageEntry> {
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    let file = format!("{:016x}-{}.{}", h.finish(), data.len(), kind.ext());
    let entry = ImageEntry { file, kind, width, height, bytes: data.len() };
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
}

/// Clipboard history, newest first, without duplicates.
#[derive(Default)]
pub struct History {
    pub items: Vec<Entry>,
}

impl History {
    pub fn load() -> History {
        let mut items = fs::read(history_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<HistoryFile>(&b).ok())
            .map(|h| h.items)
            .unwrap_or_default();
        // Drop image entries whose file has gone missing.
        items.retain(|e| match e {
            Entry::Image(img) => img.path().exists(),
            Entry::Text(_) => true,
        });
        History { items }
    }

    pub fn save(&self) {
        let file = HistoryFile { items: self.items.clone() };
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
    pub fn push(&mut self, entry: Entry, max: usize) -> bool {
        if let Entry::Text(t) = &entry {
            if t.is_empty() || t.len() > MAX_ITEM_BYTES {
                return false;
            }
        }
        if self.items.first() == Some(&entry) {
            return false;
        }
        self.items.retain(|e| e != &entry);
        self.items.insert(0, entry);
        self.items.truncate(max);
        true
    }

    pub fn truncate(&mut self, max: usize) {
        self.items.truncate(max);
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Delete image files no longer referenced by history.
    pub fn gc_images(&self) {
        let keep: HashSet<&str> = self
            .items
            .iter()
            .filter_map(|e| match e {
                Entry::Image(i) => Some(i.file.as_str()),
                _ => None,
            })
            .collect();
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
        let json = serde_json::to_string(&HistoryFile { items: vec![t("a"), img.clone()] }).unwrap();
        let back: HistoryFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.items, vec![t("a"), img]);
    }

    #[test]
    fn titles() {
        assert_eq!(menu_title("  hello\n\n  world  ", 50), "hello world");
        assert_eq!(menu_title("abcdef", 3), "abc…");
        assert_eq!(menu_title(" \n\t", 10), "(whitespace)");
    }
}
