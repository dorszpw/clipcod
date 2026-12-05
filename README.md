# Clipcod

A small macOS menu bar clipboard history manager written in Rust, inspired by how Clipmenu works.

## Features (v0.1)
- Menu bar icon with your clipboard history: text and images (PNG/TIFF, e.g. screenshots), newest first, duplicates collapse.
- Formatted text (RTF/HTML) is kept, but picking an entry pastes plain text by default. Hold ⌥ while choosing
  (click, Return or its number key) to paste with the original formatting. Preferences can flip the default.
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
`"ctrl+alt+KeyC"`), `paste_on_select`, `persist_history`, `ignore_concealed`, `capture_images`, `max_image_mb` (default 20), `paste_plain_by_default` (default true).

## Install from a release
Download `Clipcod-<version>.dmg` from the GitHub Releases page, open it and drag Clipcod into Applications.
The build is universal (Apple Silicon and Intel).

The app is not notarized by Apple (that needs a paid Developer ID), so the first launch is blocked.
Open it once, then go to System Settings → Privacy & Security and click "Open Anyway". Alternatively run:

    xattr -dr com.apple.quarantine /Applications/Clipcod.app

## Publish a release (GitHub Actions)
Bump `version` in Cargo.toml, merge to main, then run **Actions → Release → Run workflow**.
It tests, builds the universal .dmg on a macOS runner and publishes release `v<version>` with the .dmg attached.
It refuses to run if that version is already released.

## Make a release build locally

    scripts/dmg.sh   # builds target/Clipcod-<version>.dmg (needs: rustup target add aarch64-apple-darwin x86_64-apple-darwin)
