#!/usr/bin/env python3
"""Put a console's custom-client signing key into the source before an
embedded Companion build.

The console signs the config it compiles into the build with its own seed
(neodesk-server console/generator). The build checks that config, and the
app checks it at every start and checks its updates, with the public key
in res/neodesk/custom-client-signing.pub. The console's local builder
writes its key there; a build on GitHub Actions gets it as an input and
writes it with this script.

    python3 scripts/set_custom_client_signing_key.py <base64 public key>
"""

from __future__ import annotations

import base64
import binascii
import sys
from pathlib import Path

KEY_FILE = Path(__file__).resolve().parents[1] / "res" / "neodesk" / "custom-client-signing.pub"


def checked_key(text: str) -> str:
    text = text.strip()
    try:
        raw = base64.b64decode(text, validate=True)
    except (binascii.Error, ValueError) as exc:
        raise SystemExit(f"the signing key is not base64: {exc}")
    if len(raw) != 32:
        raise SystemExit(f"the signing key has {len(raw)} bytes, not 32")
    return text


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        raise SystemExit(__doc__)
    key = checked_key(argv[1])
    KEY_FILE.write_text(key + "\n", encoding="utf-8")
    print(f"custom-client signing key set: {key}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
