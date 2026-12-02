#!/usr/bin/env python3
"""Write manifest.json and SHA256SUMS of a NeoDesk Companion release.

Reads the packages in the given folder, which must all be named
NeoDesk-Companion-<version>-<...> (generate_release_download_table.py,
COMPANION_ASSET), and writes the manifest the console's release import
checks: schema 1, sku neodesk-companion, generic, no external config, and
every package with its platform, arch, format, SHA-256 and size. The
signature (manifest.sig) comes from sign_release_manifest.py afterwards.

    python3 scripts/write_companion_manifest.py out --version 0.0.13 --commit <sha>
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from generate_release_download_table import COMPANION_ASSET, classify_companion  # noqa: E402

SKU = "neodesk-companion"
# Files the release carries besides the packages.
NOT_PACKAGES = {"manifest.json", "manifest.sig", "SHA256SUMS"}


def build_manifest(folder: Path, version: str, commit: str) -> dict:
    assets = []
    for item in sorted(folder.iterdir()):
        if not item.is_file() or item.name in NOT_PACKAGES:
            continue
        m = COMPANION_ASSET.match(item.name)
        hit = classify_companion(item.name)
        if not m or not hit or m.group(1) != "Companion" or m.group(2) != version:
            raise SystemExit(f"unexpected Companion asset name: {item.name}")
        platform, arch, fmt = hit
        data = item.read_bytes()
        assets.append({
            "name": item.name,
            "platform": platform,
            "arch": arch,
            "format": fmt,
            "sha256": hashlib.sha256(data).hexdigest(),
            "size": len(data),
        })
    if not assets:
        raise SystemExit(f"no Companion packages in {folder}")
    rollout_protocol = Path(__file__).resolve().parents[1] / "res/neodesk/companion-rollout-protocol"
    return {
        "schema_version": 1,
        "sku": SKU,
        # The installed Companion's updater compares it with its own
        "version": version,
        "generic": True,
        "source_commit": commit,
        "external_config": False,
        "rollout_protocol": int(rollout_protocol.read_text().strip()),
        "assets": assets,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    args = parser.parse_args()
    manifest = build_manifest(args.folder, args.version, args.commit)
    (args.folder / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    (args.folder / "SHA256SUMS").write_text(
        "".join(f"{a['sha256']}  {a['name']}\n" for a in manifest["assets"]), encoding="utf-8"
    )
    print(f"manifest.json: {len(manifest['assets'])} packages, sku {SKU}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
