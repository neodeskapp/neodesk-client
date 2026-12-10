#!/usr/bin/env python3
"""Check the notarisation of macos_codesign.sh against a stand-in rcodesign:
an upload to Apple's storage that fails is sent again as a new submission."""

from __future__ import annotations

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "macos_codesign.sh"

# Fails the upload of the first FAKE_UPLOAD_FAILS submissions the way
# rcodesign does when the runner can't reach S3, then accepts.
RCODESIGN = """#!/bin/sh
case "$1" in
  notary-submit)
    n=$(( $(cat "$FAKE_DIR/submits" 2>/dev/null || echo 0) + 1 ))
    echo "$n" > "$FAKE_DIR/submits"
    echo "created submission ID: 4434c7c2-b04f-4b84-8b03-00000000000$n"
    echo "uploading asset to s3://notary-submissions-prod/prod/x:4434c7c2"
    if [ "$n" -le "$FAKE_UPLOAD_FAILS" ]; then
      echo "Error: s3 upload error: dispatch failure: timeout: error trying to connect: HTTP connect timeout occurred after 3.1s"
      exit 1
    fi
    echo "poll state after 5s: Accepted"
    ;;
  notary-log)
    echo "Error: appstore connect error: NOT_FOUND"
    exit 1
    ;;
  *)
    echo "unexpected rcodesign $*" >&2
    exit 2
    ;;
esac
"""

XCRUN = """#!/bin/sh
echo "xcrun $*" >> "$FAKE_DIR/xcrun"
"""


class Notarize(unittest.TestCase):
    def run_notarize(self, upload_fails: int) -> tuple[subprocess.CompletedProcess, int, str]:
        with tempfile.TemporaryDirectory() as tmp:
            bin_dir = Path(tmp) / "bin"
            bin_dir.mkdir()
            for name, text in (("rcodesign", RCODESIGN), ("xcrun", XCRUN)):
                (bin_dir / name).write_text(text)
                (bin_dir / name).chmod(0o755)
            app = Path(tmp) / "NeoDesk Desktop.app"
            app.mkdir()
            env = dict(os.environ, PATH=f"{bin_dir}{os.pathsep}{os.environ['PATH']}", RUNNER_TEMP=tmp,
                       FAKE_DIR=tmp, FAKE_UPLOAD_FAILS=str(upload_fails), NOTARY_RETRY_SLEEP="0",
                       MACOS_NOTARIZE_JSON='{"issuer_id": "issuer", "key_id": "key", "private_key": "key"}')
            out = subprocess.run(["bash", str(SCRIPT), "notarize", str(app)], env=env,
                                 capture_output=True, text=True, timeout=60)
            submits = int((Path(tmp) / "submits").read_text())
            stapled = (Path(tmp) / "xcrun").read_text() if (Path(tmp) / "xcrun").exists() else ""
            return out, submits, stapled

    def test_accepted_at_once(self) -> None:
        out, submits, stapled = self.run_notarize(0)
        self.assertEqual(out.returncode, 0, out.stdout + out.stderr)
        self.assertEqual(submits, 1)
        self.assertIn("stapler staple", stapled)

    def test_a_failed_upload_is_sent_again(self) -> None:
        out, submits, stapled = self.run_notarize(2)
        self.assertEqual(out.returncode, 0, out.stdout + out.stderr)
        self.assertEqual(submits, 3)
        self.assertIn("stapler staple", stapled)
        self.assertIn("sending NeoDesk Desktop.app again", out.stdout)

    def test_gives_up_after_three_uploads(self) -> None:
        out, submits, stapled = self.run_notarize(5)
        self.assertNotEqual(out.returncode, 0)
        self.assertEqual(submits, 3)
        self.assertEqual(stapled, "")
        self.assertIn("failed 3 times", out.stderr)
        self.assertIn("Apple got no file to check", out.stderr)


if __name__ == "__main__":
    unittest.main()
