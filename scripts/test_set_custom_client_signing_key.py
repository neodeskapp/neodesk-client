#!/usr/bin/env python3
"""Check set_custom_client_signing_key.py: only a 32-byte base64 key goes
into the source."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from set_custom_client_signing_key import checked_key  # noqa: E402


class SetCustomClientSigningKey(unittest.TestCase):
    def test_takes_a_32_byte_key(self) -> None:
        key = "q/rt2VD4w5uQuSMp4C02Q+dHKfICxbEvsDPHYFPqV34="
        self.assertEqual(checked_key(f"  {key}\n"), key)

    def test_refuses_other_text(self) -> None:
        for text in ["", "not base64!", "YWJj", "q/rt2VD4w5uQuSMp4C02Q+dHKfICxbEvsDPHYFPqV34=AAAA"]:
            with self.assertRaises(SystemExit, msg=text):
                checked_key(text)


if __name__ == "__main__":
    unittest.main()
