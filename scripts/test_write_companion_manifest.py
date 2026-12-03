#!/usr/bin/env python3
"""Check write_companion_manifest.py: the manifest names the Companion's
version, which installed Companions compare with their own before they
take an update from their server."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from write_companion_manifest import build_manifest  # noqa: E402


class WriteCompanionManifest(unittest.TestCase):
    def test_names_the_version_and_every_package(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "NeoDesk-Companion-0.0.15-x64.msi").write_bytes(b"msi")
            (folder / "NeoDesk-Companion-0.0.15-x64.exe").write_bytes(b"exe!")
            (folder / "manifest.sig").write_text("not a package")
            manifest = build_manifest(folder, "0.0.15", "abc")
        self.assertEqual(manifest["version"], "0.0.15")
        self.assertEqual(manifest["sku"], "neodesk-companion")
        self.assertIs(manifest["generic"], True)
        self.assertIs(manifest["external_config"], False)
        self.assertEqual(manifest["rollout_protocol"], 1)
        by_name = {a["name"]: a for a in manifest["assets"]}
        self.assertEqual(set(by_name), {"NeoDesk-Companion-0.0.15-x64.msi", "NeoDesk-Companion-0.0.15-x64.exe"})
        self.assertEqual(by_name["NeoDesk-Companion-0.0.15-x64.exe"]["size"], 4)
        self.assertEqual(by_name["NeoDesk-Companion-0.0.15-x64.msi"]["format"], "msi")

    def test_refuses_a_package_of_another_version(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "NeoDesk-Companion-0.0.14-x64.msi").write_bytes(b"msi")
            with self.assertRaises(SystemExit):
                build_manifest(folder, "0.0.15", "abc")


if __name__ == "__main__":
    unittest.main()
