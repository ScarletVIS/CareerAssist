#!/usr/bin/env bash
# Linux: run Tauri against a disposable copy of the desktop data directory.
set -euo pipefail

source_profile="${XDG_DATA_HOME:-$HOME/.local/share}/app.careerassist.desktop"
if [[ ! -d "$source_profile" ]]; then
    printf 'CareerAssist profile not found: %s\n' "$source_profile" >&2
    exit 1
fi

# Keep both the copy and build scratch files off the quota-limited /tmp.
mkdir -p -- "$HOME/.cache"
work=$(mktemp -d -- "$HOME/.cache/careerassist-dev.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT
mkdir -- "$work/data" "$work/tmp"
# Follow a symlink to the profile itself, but never traverse browser links.
cp -aH --reflink=auto -- "$source_profile" "$work/data/"
for file in "$work/data/app.careerassist.desktop/"{careerassist.sqlite3*,*.json}; do
    if [[ -L "$file" ]]; then
        printf 'Refusing to use a linked profile file: %s\n' "${file##*/}" >&2
        exit 1
    fi
done

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
XDG_DATA_HOME="$work/data" TMPDIR="$work/tmp" cargo tauri dev "$@"
