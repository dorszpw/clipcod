# Clipcod

A small macOS menu bar clipboard history manager written in Rust, inspired by how Clipmenu works.

## Features
- Menu bar icon with your clipboard history: text and images (PNG/TIFF, e.g. screenshots), newest first, duplicates collapse.
- Formatted text (RTF/HTML) is kept, but picking an entry pastes plain text by default. Hold ⌥ while choosing
  (click, Return or its number key) to paste with the original formatting. Preferences can flip the default.
- Images show as thumbnails with their size; picking one puts the image back on the clipboard.
- First N entries shown inline with number shortcuts 1–9, 0; older entries grouped in folders of 10.
- Global hotkey (default ⇧⌘V) pops the history menu at the mouse pointer.
- Picking an entry copies it and pastes it into the frontmost app (needs Accessibility permission).
- History persists across restarts in `~/Library/Application Support/Clipcod/` (history.json plus images/).
- Clips older than 7 days are deleted automatically (Preferences → Delete Clips After; 1–90 days or Never).
- Hold ⌘ in the menu to delete a single entry.
- Items marked concealed by password managers are skipped.
- Entries that look like passwords or API keys show as one character and bullets, plus what they look like
  (e.g. `x•••••••  GitHub token`; for known key formats the character after the fixed prefix).
  Hold ⌃ in the menu to see the real text; picking a hidden entry still pastes the real value.
- Preferences submenu: history size, inline count, hotkey, paste-after-select, persistence, password skipping,
  masking.
  Everything else lives in `config.json` next to the history (Preferences → Open Config File…).

## Security and privacy
- **Where clips live:** only on this Mac, in `~/Library/Application Support/Clipcod/`. The folders are
  readable only by your user (0700) and each file is created 0600. Clips are **not encrypted** by Clipcod.
- **Turn on FileVault (recommended).** Without it, anyone with your laptop or its disk can read the clip
  history (and the rest of your files). System Settings → Privacy & Security → FileVault.
- **How long:** clips are deleted after 7 days by default, or sooner when newer copies push them past the
  history size (default 50). Clear History removes everything, including stored images and formatting.
  Turning off "Remember History After Quit" keeps history only in memory.
- **Backups:** the data folder is excluded from Time Machine by default (Preferences → Keep History Out of Time Machine).
- **Passwords:** copies that password managers mark as concealed or transient (the nspasteboard.org convention,
  used by e.g. 1Password, Bitwarden, KeePassXC) are never stored. Copies from apps that don't mark them are.
  If you turn skipping off, those copies are kept but always shown masked.
- **Masking:** with "Mask Passwords and API Keys" on (the default), the menu hides entries that look like
  secrets: known key formats (GitHub, GitLab, AWS, OpenAI, Anthropic, Stripe, Slack, Google, npm, Twilio,
  SendGrid, DigitalOcean, Hugging Face, Azure DevOps, JWTs, private key blocks) and short random-looking passwords.
  Detection is deliberately cautious, so some secrets (e.g. passwords made of words) stay visible.
  Masking only changes what the menu shows; the history file still holds the real text.
- **No network:** Clipcod makes no network connections and sends no telemetry. Clip contents are never logged.
- **Permissions:** Accessibility is used only to press ⌘V after you pick an entry. The hotkey uses the system
  hotkey API, so Clipcod does not see other keystrokes.

## Build
Requires Xcode Command Line Tools and Rust (rustup).

    scripts/bundle.sh            # builds target/Clipcod.app
    scripts/bundle.sh --install  # also copies to ~/Applications and launches it

On first paste, macOS asks to grant Clipcod Accessibility access
(System Settings → Privacy & Security → Accessibility). Rebuilding changes the ad-hoc signature,
so you may need to toggle it off and on after an update.

## Config keys
`max_history`, `inline_items`, `folder_size`, `title_length`, `hotkey` (e.g. `"cmd+shift+v"`,
`"ctrl+alt+KeyC"`), `paste_on_select`, `persist_history`, `ignore_concealed`, `capture_images`, `max_image_mb` (default 20), `paste_plain_by_default` (default true), `max_age_days` (default 7, 0 = never), `exclude_from_backups` (default true), `mask_secrets` (default true).

## Install from a release
Download `Clipcod-<version>.dmg` from the GitHub Releases page, open it and drag Clipcod into Applications.
The build is universal (Apple Silicon and Intel).

The app is not notarized by Apple (that needs a paid Developer ID), so the first launch is blocked.
Open it once, then go to System Settings → Privacy & Security and click "Open Anyway". Alternatively run:

    xattr -dr com.apple.quarantine /Applications/Clipcod.app

## Licenses
Clipcod is MIT licensed (see LICENSE). All dependencies are permissively licensed (MIT, Apache-2.0, Zlib,
Unlicense); where a crate offers a choice it is used under MIT. `scripts/third_party_licenses.py` collects
their notices into `THIRD_PARTY_LICENSES.txt`, which the build puts inside the app and on the disk image.
CI runs `cargo deny check licenses` (config in `deny.toml`) on every pull request.

## Development checks
Every pull request runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`
on a macOS runner (`.github/workflows/ci.yml`). Run the same locally before pushing.

## Publish a release (GitHub Actions)
Bump `version` in Cargo.toml, merge to main, then run **Actions → Release → Run workflow**.
Optionally type the version (e.g. `0.3.0`) so it shows in the run list; the run fails if it doesn't match Cargo.toml.
The job name and run summary always show the version, commit, release link and .dmg checksum.
It tests, builds the universal .dmg on a macOS runner and publishes release `v<version>` with the .dmg attached.
It refuses to run if that version is already released.

## Make a release build locally

    scripts/dmg.sh   # builds target/Clipcod-<version>.dmg (needs: rustup target add aarch64-apple-darwin x86_64-apple-darwin)
