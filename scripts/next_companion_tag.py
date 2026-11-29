#!/usr/bin/env python3
"""Print the tag of the next NeoDesk Companion release.

Reads the existing tags, one per line, from stdin and prints
companion-v<major>.<minor>.<patch + 1> of the highest Companion version.
The Companion continues the Support Agent's numbers, so support-v* tags
count as well as companion-v* ones; pre-release tags (companion-v0.1.0-rc.1)
are left out. A manual run of neodesk-companion-release.yml uses it; a tag
pushed by hand needs no script.

    git tag -l 'companion-v*' 'support-v*' | python3 scripts/next_companion_tag.py
"""

from __future__ import annotations

import re
import sys
from collections.abc import Iterable

TAG = re.compile(r"(?:companion|support)-v(\d+)\.(\d+)\.(\d+)")


def companion_version(tag: str) -> tuple[int, int, int] | None:
    """The version of a Companion or Support Agent release tag, else None."""
    m = TAG.fullmatch(tag.strip())
    if not m:
        return None
    return int(m.group(1)), int(m.group(2)), int(m.group(3))


def next_companion_tag(tags: Iterable[str]) -> str:
    versions = [v for v in (companion_version(t) for t in tags) if v]
    major, minor, patch = max(versions, default=(0, 0, 0))
    return f"companion-v{major}.{minor}.{patch + 1}"


def main() -> int:
    if len(sys.argv) != 1:
        print("usage: next_companion_tag.py < tags", file=sys.stderr)
        return 2
    print(next_companion_tag(sys.stdin))
    return 0


if __name__ == "__main__":
    sys.exit(main())
