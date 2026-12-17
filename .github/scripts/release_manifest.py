"""Generate a Tauri 2 manifest from the verified installers for one stable release."""
import base64
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from urllib.parse import quote


def stable_version(tag):
    if not re.fullmatch(r"v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", tag):
        raise ValueError("Expected a stable vX.Y.Z tag")
    return tag[1:]


def release_notes(directory, tag):
    english = directory / f"{tag}.md"
    russian = directory / f"{tag}.ru.md"
    en = english.read_text(encoding="utf-8").strip()
    ru = russian.read_text(encoding="utf-8").strip()
    # Catch missing text and swapped translations before building a stable release.
    if not re.search(r"[a-zA-Z]", en) or re.search(r"[а-яА-ЯёЁ]", en):
        raise ValueError(f"Expected English release notes in {english}")
    if not re.search(r"[а-яА-ЯёЁ]", ru):
        raise ValueError(f"Expected Russian release notes in {russian}")
    return en, ru


def manifest(directory, repository, tag, public_key, notes_directory):
    version = stable_version(tag)
    en, ru = release_notes(notes_directory, tag)
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", repository, re.ASCII):
        raise ValueError("Expected a GitHub owner/repository")
    formats = {
        "*.deb": ["linux-x86_64-deb"],
        "*-setup.exe": ["windows-x86_64-nsis"],
        "*.app.tar.gz": ["darwin-x86_64-app", "darwin-aarch64-app"],
        "*.dmg": [],  # downloadable disk image for manual installation
    }
    platforms = {}
    with tempfile.TemporaryDirectory() as work:
        key = Path(work) / "updater.pub"
        key.write_bytes(base64.b64decode(public_key.strip(), validate=True))
        for pattern, targets in formats.items():
            files = list(directory.glob(pattern))
            if len(files) != 1 or files[0].stat().st_size == 0:
                raise ValueError(f"Expected exactly one non-empty {pattern} package")
            package = files[0]
            signature = Path(f"{package}.sig").read_text().strip()
            decoded = Path(work) / "package.minisig"
            decoded.write_bytes(base64.b64decode(signature, validate=True))
            subprocess.run(
                ["minisign", "-V", "-q", "-p", key, "-x", decoded, "-m", package],
                check=True,
            )
            if not any(line.startswith("trusted comment: ") and f"version:{version}" in line.split("\t")
                       for line in decoded.read_text().splitlines()):
                raise ValueError(f"Signature for {package.name} does not cover version {version}")
            for target in targets:
                platforms[target] = {
                    "url": f"https://github.com/{repository}/releases/download/{tag}/{quote(package.name)}",
                    "signature": signature,
                }
    return {"version": version, "notes": en, "notesRu": ru, "platforms": platforms}


if __name__ == "__main__":
    directory, repository, tag, notes_directory = sys.argv[1:]
    result = manifest(Path(directory), repository, tag, os.environ["CAREERASSIST_UPDATE_PUBKEY"],
                      Path(notes_directory))
    print(json.dumps(result, indent=2))
