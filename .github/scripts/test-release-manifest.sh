#!/usr/bin/env bash
# Reproduce the signing and verification used for release assets with a temporary key.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/assets"
cargo tauri signer generate --ci --password 'fixture' --write-keys "$work/key" >/dev/null
export TAURI_SIGNING_PRIVATE_KEY_PATH="$work/key" TAURI_SIGNING_PRIVATE_KEY_PASSWORD='fixture'
CAREERASSIST_UPDATE_PUBKEY=$(cat "$work/key.pub")
export CAREERASSIST_UPDATE_PUBKEY
for name in test.deb test-setup.exe test.app.tar.gz test.dmg; do
  echo "example $name" > "$work/assets/$name"
  cargo tauri signer sign --app-version 1.2.3 "$work/assets/$name" >/dev/null
done
echo "Групповой импорт" > "$work/notes.md"
generate() {
  python3 .github/scripts/release_manifest.py "$work/assets" example/CareerAssist "$1" "$work/notes.md"
}
generate v1.2.3 > "$work/latest.json"
generate v1.2.3 | cmp - "$work/latest.json"
python3 - "$work/latest.json" "$work/assets" <<'PY'
import json
import sys
from pathlib import Path
manifest = json.loads(Path(sys.argv[1]).read_text())
assert manifest["version"] == "1.2.3"
assert manifest["notes"] == "Групповой импорт"
expected = {
    "linux-x86_64-deb": "test.deb", "windows-x86_64-nsis": "test-setup.exe",
    "darwin-aarch64-app": "test.app.tar.gz", "darwin-x86_64-app": "test.app.tar.gz",
}
assert manifest["platforms"].keys() == expected.keys()
for target, name in expected.items():
    assert manifest["platforms"][target] == {
        "url": f"https://github.com/example/CareerAssist/releases/download/v1.2.3/{name}",
        "signature": (Path(sys.argv[2]) / f"{name}.sig").read_text().strip(),
    }
PY
if generate v1.2.4 >/dev/null 2>&1; then echo 'Wrong signed version passed'; exit 1; fi
echo 'modified' >> "$work/assets/test-setup.exe"
if generate v1.2.3 >/dev/null 2>&1; then echo 'Modified installer passed'; exit 1; fi
