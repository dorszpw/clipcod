#!/usr/bin/env python3
"""Write THIRD_PARTY_LICENSES.txt for everything compiled into Clipcod on macOS.

Usage: scripts/third_party_licenses.py OUTPUT_FILE

Reads `cargo metadata` for the Apple targets, picks the MIT license wherever a crate
offers a choice (all current dependencies do), and copies each crate's MIT license
text plus any NOTICE / third-party notice files. Crates published without a license
file get the text from licenses/ in this repository. Fails if a crate has no usable
MIT text, so a new dependency can't slip into a release without its notice.
"""
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGETS = ["aarch64-apple-darwin", "x86_64-apple-darwin"]
FALLBACK = {"madsmtm/objc2": "objc2-LICENSE-MIT.txt"}
MIT_NAMES = ["LICENSE-MIT", "LICENSE-MIT.txt", "LICENSE-MIT.md", "LICENSE.txt", "LICENSE", "LICENSE.md"]
EXTRA_PREFIXES = ("NOTICE", "LICENSE-THIRD-PARTY")


def packages():
    found = {}
    for target in TARGETS:
        out = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
            cwd=ROOT, check=True, capture_output=True, text=True,
        ).stdout
        meta = json.loads(out)
        in_build = {n["id"] for n in meta["resolve"]["nodes"]}
        for p in meta["packages"]:
            if p["id"] in in_build and p["source"] is not None:
                found[(p["name"], p["version"])] = p
    return [found[k] for k in sorted(found)]


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().strip()


def mit_text(p):
    lic = p.get("license") or ""
    if "MIT" not in lic:
        sys.exit(f"{p['name']} {p['version']}: license '{lic}' does not offer MIT; add it by hand")
    d = os.path.dirname(p["manifest_path"])
    for name in MIT_NAMES:
        path = os.path.join(d, name)
        if os.path.isfile(path):
            text = read(path)
            if "Permission is hereby granted" in text:
                return text
    for repo, fname in FALLBACK.items():
        if repo in (p.get("repository") or ""):
            return read(os.path.join(ROOT, "licenses", fname))
    sys.exit(f"{p['name']} {p['version']}: no MIT license text found; add one to licenses/")


def extras(p):
    d = os.path.dirname(p["manifest_path"])
    out = []
    for name in sorted(os.listdir(d)):
        if name.upper().startswith(EXTRA_PREFIXES) and os.path.isfile(os.path.join(d, name)):
            out.append((name, read(os.path.join(d, name))))
    return out


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    pkgs = packages()
    parts = [
        "Clipcod includes the following third-party software.\n"
        "Where a component is offered under several licenses, Clipcod uses it under the MIT license.\n",
        "=" * 72,
        "Rust standard library (https://github.com/rust-lang/rust), MIT license\n",
        read(os.path.join(ROOT, "licenses", "rust-LICENSE-MIT.txt")),
    ]
    for p in pkgs:
        url = p.get("repository") or f"https://crates.io/crates/{p['name']}"
        parts += ["", "=" * 72, f"{p['name']} {p['version']} ({url})",
                  f"Declared license: {p.get('license')}; used under: MIT\n", mit_text(p)]
        for name, text in extras(p):
            parts += ["", f"--- {name} ---", text]
    with open(sys.argv[1], "w", encoding="utf-8") as f:
        f.write("\n".join(parts) + "\n")
    print(f"Wrote {sys.argv[1]} ({len(pkgs)} crates + Rust standard library)")


if __name__ == "__main__":
    main()
