# Clipcod

A small macOS menu bar clipboard history manager written in Rust, inspired by how Clipmenu works.

## Features (v0.1)
- Menu bar icon with your clipboard history: text and images (PNG/TIFF, e.g. screenshots), newest first, duplicates collapse.
- Images show as thumbnails with their size; picking one puts the image back on the clipboard.
- First N entries shown inline with number shortcuts 1–9, 0; older entries grouped in folders of 10.
- Global hotkey (default ⇧⌘V) pops the history menu at the mouse pointer.
- Picking an entry copies it and pastes it into the frontmost app (needs Accessibility permission).
- History persists across restarts in `~/Library/Application Support/Clipcod/` (history.json plus images/, mode 0600).
- Items marked concealed by password managers are skipped.
- Preferences submenu: history size, inline count, hotkey, paste-after-select, persistence, password skipping.
  Everything else lives in `config.json` next to the history (Preferences → Open Config File…).

## Build
Requires Xcode Command Line Tools and Rust (rustup).

    scripts/bundle.sh            # builds target/Clipcod.app
    scripts/bundle.sh --install  # also copies to ~/Applications and launches it

On first paste, macOS asks to grant Clipcod Accessibility access
(System Settings → Privacy & Security → Accessibility). Rebuilding changes the ad-hoc signature,
so you may need to toggle it off and on after an update.

## Config keys
`max_history`, `inline_items`, `folder_size`, `title_length`, `hotkey` (e.g. `"cmd+shift+v"`,
`"ctrl+alt+KeyC"`), `paste_on_select`, `persist_history`, `ignore_concealed`, `capture_images`, `max_image_mb` (default 20).
