#!/usr/bin/env python3
"""Check write_desktop_release_list.py, which writes the list Desktop's update check reads."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from write_desktop_release_list import release_list  # noqa: E402


def r(tag: str, pre: bool = False, draft: bool = False) -> dict:
    return {"tagName": tag, "isPrerelease": pre, "isDraft": draft}


class ReleaseList(unittest.TestCase):
    def test_newest_stable_and_newest_prerelease(self) -> None:
        releases = [
            r("companion-v0.0.14"),
            r("desktop-v1.6.0-rc.2", pre=True),
            r("desktop-v1.6.0-rc.1", pre=True),
            r("support-v0.0.12"),
            r("desktop-v1.5.0"),
            r("desktop-v1.4.0"),
        ]
        self.assertEqual(
            release_list(releases),
            [
                {"tag_name": "desktop-v1.6.0-rc.2", "prerelease": True, "draft": False},
                {"tag_name": "desktop-v1.5.0", "prerelease": False, "draft": False},
            ],
        )

    def test_skips_drafts_slash_tags_and_dev_builds(self) -> None:
        releases = [
            r("desktop-v1.7.0", draft=True),
            r("desktop/1.6.1"),
            r("dev-42-abcdef0", pre=True),
            r("desktop-v1.6.0"),
        ]
        self.assertEqual(
            release_list(releases),
            [{"tag_name": "desktop-v1.6.0", "prerelease": False, "draft": False}],
        )

    def test_a_suffix_makes_a_prerelease(self) -> None:
        self.assertEqual(
            release_list([r("desktop-v1.6.0-rc.3")]),
            [{"tag_name": "desktop-v1.6.0-rc.3", "prerelease": True, "draft": False}],
        )

    def test_nothing_to_list(self) -> None:
        self.assertEqual(release_list([r("companion-v0.0.1")]), [])


if __name__ == "__main__":
    unittest.main()
