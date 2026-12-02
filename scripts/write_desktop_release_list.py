#!/usr/bin/env python3
"""Writes neodesk-desktop-releases.json, the list Desktop's update check reads.

The file names the newest stable and the newest pre-release desktop release
(desktop-v<version>), in the form of GitHub's API release list, newest
first. The release workflow puts it on the latest release, where the app
reads it from releases/latest/download/ without the API's limit of 60
requests an hour per address (src/updater/release.rs, RELEASE_LIST_FILE).
The file only says which release to look at; the app still checks the
release's signed SHA256SUMS before it installs anything.

Reads `gh release list --json tagName,isDraft,isPrerelease` on stdin
(newest first, as gh lists them) and writes the file to the path given:
  gh release list --limit 100 --json tagName,isDraft,isPrerelease \
    | python3 scripts/write_desktop_release_list.py neodesk-desktop-releases.json
"""

from __future__ import annotations

import json
import re
import sys

TAG = re.compile(r"^desktop-v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.+-]+)?$")


def release_list(releases: list[dict]) -> list[dict]:
    """The newest pre-release and the newest stable desktop release."""
    stable = None
    pre = None
    for r in releases:
        tag = r.get("tagName", "")
        if r.get("isDraft") or not TAG.match(tag):
            continue
        # A version with a suffix is a pre-release even when GitHub doesn't say so
        if r.get("isPrerelease") or "-" in tag[len("desktop-v"):]:
            if pre is None:
                pre = tag
        elif stable is None:
            stable = tag
    out = []
    if pre is not None:
        out.append({"tag_name": pre, "prerelease": True, "draft": False})
    if stable is not None:
        out.append({"tag_name": stable, "prerelease": False, "draft": False})
    return out


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    releases = json.load(sys.stdin)
    out = release_list(releases)
    if not out:
        print("no desktop release to list", file=sys.stderr)
        return 1
    with open(sys.argv[1], "w", encoding="utf-8") as f:
        json.dump(out, f)
        f.write("\n")
    print(json.dumps(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
