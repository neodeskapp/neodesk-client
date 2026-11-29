#!/usr/bin/env python3
"""Check next_companion_tag.py, which names a manual Companion release."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from next_companion_tag import companion_version, next_companion_tag  # noqa: E402


class NextCompanionTag(unittest.TestCase):
    def test_continues_the_support_agent_numbers(self) -> None:
        tags = ["support-v0.0.9", "support-v0.0.12\n", "support-v0.0.10", "desktop-v1.5.0"]
        self.assertEqual(next_companion_tag(tags), "companion-v0.0.13")

    def test_companion_tags_count_numerically(self) -> None:
        tags = ["support-v0.0.12", "companion-v0.0.13", "companion-v0.0.9", "companion-v0.1.2"]
        self.assertEqual(next_companion_tag(tags), "companion-v0.1.3")

    def test_leaves_out_pre_releases_and_other_tags(self) -> None:
        tags = ["companion-v0.0.14-rc.1", "support-v0.0.12", "companion/0.0.20", "desktop-v9.9.9"]
        self.assertEqual(next_companion_tag(tags), "companion-v0.0.13")

    def test_first_release_without_tags(self) -> None:
        self.assertEqual(next_companion_tag([]), "companion-v0.0.1")

    def test_reads_both_prefixes(self) -> None:
        self.assertEqual(companion_version("support-v0.0.12"), (0, 0, 12))
        self.assertEqual(companion_version("companion-v1.2.3"), (1, 2, 3))
        self.assertIsNone(companion_version("desktop-v1.5.0"))


if __name__ == "__main__":
    unittest.main()
