#!/usr/bin/env python3
"""Write neodesk-desktop-manifest.json, the manifest Desktop's updater checks
(src/updater/release.rs), into a release folder.

    python3 scripts/write_desktop_manifest.py dist/clean --version 1.6.0

It lists every package of NeoDesk Desktop in the folder with its SHA-256 and
size. NeoDesk Headless, whose packages the same release carries, is left
out: Desktop never updates to it.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

MANIFEST = "neodesk-desktop-manifest.json"


def is_desktop_package(name: str) -> bool:
    return name.startswith("neodesk-") and not name.startswith("neodesk-headless") and name != MANIFEST


def manifest(folder: Path, version: str) -> dict:
    assets = []
    for path in sorted(folder.iterdir()):
        if not path.is_file() or not is_desktop_package(path.name):
            continue
        assets.append({
            "name": path.name,
            "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
            "size": path.stat().st_size,
        })
    return {
        "schema_version": 1,
        "product": "neodesk-desktop",
        "sku": "neodesk-desktop",
        "variant": "clean",
        "version": version,
        "note": (
            "Official NeoDesk Desktop. No custom.txt / no Companion bake-in. "
            "Configure Settings → Network. NeoDesk Companion (incoming only) has separate companion-v* releases."
        ),
        "assets": assets,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("folder", type=Path)
    parser.add_argument("--version", required=True)
    args = parser.parse_args()
    data = manifest(args.folder, args.version)
    text = json.dumps(data, indent=2) + "\n"
    (args.folder / MANIFEST).write_text(text, encoding="utf-8")
    print(text, end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
