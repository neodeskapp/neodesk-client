#!/usr/bin/env python3
"""Check generate.py's file table: the files of the walk in its order, each
with its Brotli stream and MD5, and the same table whether one process
compresses them or several.

Needs the brotli module (pip install -r requirements.txt).
"""

from __future__ import annotations

import os
import sys
import tempfile
import unittest
from hashlib import md5
from pathlib import Path

import brotli

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import generate  # noqa: E402

LEVEL = 5


def make_folder(root: Path) -> dict:
    files = {
        "neodesk.exe": os.urandom(4000) + b"exe" * 9000,
        "librustdesk.dll": b"dll" * 30000,
        "empty.txt": b"",
        "data/app.so": bytes(range(256)) * 300,
        "data/flutter_assets/fonts/a.ttf": b"font" * 500,
        "drivers/driver.inf": b"[Version]\r\n" * 40,
    }
    for name, content in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    return files


def walk_order(root: Path) -> list:
    before = os.getcwd()
    os.chdir(root)
    try:
        return [os.path.join(base, name) for base, _, names in os.walk(".") for name in names]
    finally:
        os.chdir(before)


class FileTable(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name) / "app"
        self.files = make_folder(self.root)
        self.cwd = os.getcwd()

    def tearDown(self):
        self.tmp.cleanup()

    def check(self, table: dict, paths: list):
        self.assertEqual(list(table), paths)
        for path, (compressed, digest) in table.items():
            content = (self.root / path).read_bytes()
            self.assertEqual(compressed, brotli.compress(content, quality=LEVEL), path)
            self.assertEqual(digest, md5(content).hexdigest().encode(), path)

    def test_one_process(self):
        table = generate.generate_md5_table(str(self.root), LEVEL, jobs=1)
        self.check(table, walk_order(self.root))
        self.assertEqual(os.getcwd(), self.cwd)

    def test_several_processes_give_the_same_table(self):
        one = generate.generate_md5_table(str(self.root), LEVEL, jobs=1)
        several = generate.generate_md5_table(str(self.root), LEVEL, jobs=4)
        self.check(several, walk_order(self.root))
        self.assertEqual(list(several.items()), list(one.items()))
        self.assertEqual(os.getcwd(), self.cwd)

    def test_default_uses_the_cpus(self):
        table = generate.generate_md5_table(str(self.root), LEVEL)
        self.check(table, walk_order(self.root))

    def test_the_blob_is_the_same(self):
        blobs = []
        for jobs in (1, 3):
            table = generate.generate_md5_table(str(self.root), LEVEL, jobs=jobs)
            out = Path(self.tmp.name) / f"data-{jobs}.bin"
            generate.write_blob(table, str(out), "./neodesk.exe")
            blobs.append(out.read_bytes())
        self.assertEqual(blobs[0], blobs[1])
        self.assertTrue(blobs[0].startswith(b"rustdesk"))

    def test_excluded_file_stays_out(self):
        table = generate.generate_md5_table(str(self.root), LEVEL, "./neodesk.exe", jobs=2)
        expected = [p for p in walk_order(self.root) if generate.normalize(p) != "neodesk.exe"]
        self.check(table, expected)

    def test_missing_excluded_file_fails(self):
        with self.assertRaises(ValueError):
            generate.generate_md5_table(str(self.root), LEVEL, "./nothere.exe", jobs=2)
        self.assertEqual(os.getcwd(), self.cwd)


if __name__ == "__main__":
    unittest.main()
