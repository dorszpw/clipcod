//! Config and history persistence. Everything lives in
//! ~/Library/Application Support/Clipcod/ as JSON.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

/// Items larger than this are not kept in history (keeps the file and menu snappy).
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
        }
    }
}

impl Config {
    pub fn sanitize(&mut self) {
        self.max_history = self.max_history.clamp(1, 5000);
        self.inline_items = self.inline_items.clamp(0, 100);
        self.folder_size = self.folder_size.clamp(1, 100);
        self.title_length = self.title_length.clamp(5, 200);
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

fn write_private(path: &PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::create_dir_all(data_dir())?;
    let tmp = path.with_extension("json.tmp");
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
    if !config_path().exists() {
        save_config(&cfg);
    }
    cfg
}

pub fn save_config(cfg: &Config) {
    if let Ok(json) = serde_json::to_vec_pretty(cfg) {
        if let Err(e) = write_private(&config_path(), &json) {
            eprintln!("clipcod: could not save config: {e}");
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct HistoryFile {
    items: Vec<String>,
}

/// Clipboard history, newest first, without duplicates.
#[derive(Default)]
pub struct History {
    pub items: Vec<String>,
}

impl History {
    pub fn load() -> History {
        let items = fs::read(history_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<HistoryFile>(&b).ok())
            .map(|h| h.items)
            .unwrap_or_default();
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

    /// Put `text` on top. Returns true if history changed.
    pub fn push(&mut self, text: String, max: usize) -> bool {
        if text.is_empty() || text.len() > MAX_ITEM_BYTES {
            return false;
        }
        if self.items.first() == Some(&text) {
            return false;
        }
        self.items.retain(|t| t != &text);
        self.items.insert(0, text);
        self.items.truncate(max);
        true
    }

    pub fn truncate(&mut self, max: usize) {
        self.items.truncate(max);
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// One-line, length-limited menu title for an entry.
pub fn menu_title(text: &str, max_chars: usize) -> String {
    let flat: String = text
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    // collapse runs of spaces
    let mut out = String::with_capacity(flat.len().min(max_chars * 4));
    let mut prev_space = false;
    let mut count = 0;
    for c in flat.chars() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_dedups_and_caps() {
        let mut h = History::default();
        assert!(h.push("a".into(), 3));
        assert!(h.push("b".into(), 3));
        assert!(!h.push("b".into(), 3));
        assert!(h.push("a".into(), 3));
        assert_eq!(h.items, vec!["a", "b"]);
        h.push("c".into(), 3);
        h.push("d".into(), 3);
        assert_eq!(h.items, vec!["d", "c", "a"]);
        assert!(!h.push(String::new(), 3));
    }

    #[test]
    fn titles() {
        assert_eq!(menu_title("  hello\n\n  world  ", 50), "hello world");
        assert_eq!(menu_title("abcdef", 3), "abc…");
        assert_eq!(menu_title(" \n\t", 10), "(whitespace)");
    }
}
