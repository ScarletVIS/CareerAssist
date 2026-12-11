"""Install the exact Tauri CLI asset published by tauri-apps/tauri."""

import hashlib
import os
from pathlib import Path
from shutil import copyfileobj
import tarfile
from tempfile import TemporaryDirectory
from urllib.request import urlopen
from zipfile import ZipFile

VERSION = "2.12.6"
ASSETS = {
    ("Linux", "X64"): (
        "cargo-tauri-x86_64-unknown-linux-gnu.tgz",
        "057983293b14d88b29331f96b2e57ce9780f887e7a0b76e255844924f83118dc",
    ),
    ("Windows", "X64"): (
        "cargo-tauri-x86_64-pc-windows-msvc.zip",
        "39636fa68bc00f13dd610fb57688f292e93742978cc35395f2f1be7c540b88a1",
    ),
    ("macOS", "X64"): (
        "cargo-tauri-x86_64-apple-darwin.zip",
        "dd318ab5235a910629fe1e18560b67bd4949618deb2a4b39458a887c593524d1",
    ),
    ("macOS", "ARM64"): (
        "cargo-tauri-aarch64-apple-darwin.zip",
        "1c71c48a9aea9616a857c92bab63bc9bce113e348929493ba0bbaa4d3f4ce4c3",
    ),
}


def install(archive_path, sha256, executable):
    if hashlib.sha256(archive_path.read_bytes()).hexdigest() != sha256:
        raise SystemExit(f"SHA-256 mismatch: {archive_path.name}")
    if archive_path.suffix == ".zip":
        with ZipFile(archive_path) as archive, archive.open(executable.name) as source:
            with executable.open("wb") as destination:
                copyfileobj(source, destination)
    else:
        with tarfile.open(archive_path, "r:gz") as archive:
            member = archive.getmember(executable.name)
            if not member.isfile():
                raise SystemExit(f"Unexpected archive member: {executable.name}")
            with archive.extractfile(member) as source, executable.open("wb") as destination:
                copyfileobj(source, destination)
    executable.chmod(0o755)


def main():
    platform = os.environ["RUNNER_OS"], os.environ["RUNNER_ARCH"]
    if platform not in ASSETS:
        raise SystemExit(f"Unsupported runner platform: {' '.join(platform)}")
    filename, sha256 = ASSETS[platform]
    url = f"https://github.com/tauri-apps/tauri/releases/download/tauri-cli-v{VERSION}/{filename}"
    directory = Path(os.environ["RUNNER_TEMP"]) / "careerassist-tauri-cli"
    directory.mkdir()
    executable = directory / ("cargo-tauri.exe" if platform[0] == "Windows" else "cargo-tauri")
    with TemporaryDirectory() as temporary:
        archive = Path(temporary) / filename
        with urlopen(url, timeout=60) as source, archive.open("wb") as destination:
            copyfileobj(source, destination)
        install(archive, sha256, executable)
    with Path(os.environ["GITHUB_PATH"]).open("a", encoding="utf-8") as paths:
        print(directory, file=paths)
    print(f"Installed Tauri CLI {VERSION} for {' '.join(platform)}")


if __name__ == "__main__":
    main()
