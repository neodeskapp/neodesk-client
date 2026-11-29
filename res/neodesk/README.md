# NeoDesk `custom.txt` signing

Used by NeoDesk Desktop and the console's Companion generator.

## Files

| File | Purpose |
|------|---------|
| `custom-client-signing.pub` | NaCl/Ed25519 public key embedded in the client (`read_custom_client`) |
| `custom-client-signing.seed` | **Private** 32-byte seed (base64). Create it with the script; don't publish it |
| `custom-client-signing.seed.example` | Lab/RFC test seed matching the committed `.pub`; **replace it before production** |

## Generate keys

```bash
python scripts/generate_custom_client_signing_key.py
```

Requires `pynacl`. After generation, rebuild the client so `include_str!` picks up the new `.pub`.

**Production:** don't ship the example seed. Generate a fresh pair, embed the new `.pub` in NeoDesk Desktop releases, and store the `.seed` only on the NeoDesk console Generator module (`data/modules/neodesk-companion-generator/`, `neodesk-support-generator/` before NeoDesk 3.7).

## `custom.txt` formats

1. **Plain JSON**: accepted only by debug builds for local development. Release
   clients reject unsigned `custom.txt`:

```json
{
  "app-name": "NeoDesk",
  "default-settings": {
    "custom-rendezvous-server": "desk.example.com",
    "relay-server": "desk.example.com",
    "api-server": "http://desk.example.com:21114",
    "key": "<id_ed25519.pub>"
  }
}
```

2. **Signed blob** (production): base64(NaCl-sign(JSON)), verified with `.pub`.

Server options belong under `default-settings` (user can change) or `override-settings` (locked for fleet builds).

Top-level string keys (e.g. `"conn-type": "incoming"`, `"disable-settings": "Y"`) go into `HARD_SETTINGS`.

### NeoDesk Companion (incoming-only)

- Example: [`examples/neodesk-companion.example.json`](../../examples/neodesk-companion.example.json)

```bash
cp examples/neodesk-companion.example.json /path/to/Release/custom.txt
python scripts/sign_custom_client_config.py examples/neodesk-companion.example.json > custom.txt
```

Runtime branding: `GET /api/branding` (both SKUs). Its `mode` (`neodesk` or `custom`) and `powered_by` decide on the "Powered by NeoDesk" badge in the home window, the support session screens and About; a server without these fields gets the badge whenever its branding is its own (`src/hbbs_http/branding_answer.rs`, `poweredByBadgeShown` in `flutter/lib/models/branding_model.dart`). Joining the server: `POST /api/devices/register` (`device_type=neodesk-desktop` + `product_sku` / `conn_mode`).

### Generator templates (CI)

[`.github/workflows/neodesk-desktop-release.yml`](../../.github/workflows/neodesk-desktop-release.yml) publishes clean NeoDesk Desktop packages + `generator-templates-<version>.tar.gz`.

```bash
python scripts/pack_generator_templates.py --dist-root ./dist --out ./generator-templates --version 1.5.0 --archive
```

The NeoDesk console installs the archive from a NeoDesk Desktop release or accepts a
local upload. It verifies the archive checksum, manifest schema, platform
completeness, binary paths and injection markers before replacing an existing
module. Production builds require `NEODESK_CUSTOM_CLIENT_SIGNING_SEED` or
`data/custom-client-signing.seed`; the seed is never part of a release.
