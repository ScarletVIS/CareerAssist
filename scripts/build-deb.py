"""Build the native Linux DEB and identify its description to APT."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def main():
    root = Path(__file__).resolve().parents[1]
    os.chdir(root)
    command = ["cargo", "tauri", "build", "--ci", "--bundles", "deb"]
    if os.environ.get("GITHUB_REPOSITORY") and os.environ.get("GITHUB_SERVER_URL"):
        homepage = f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}"
        command.extend(["--config", json.dumps({"bundle": {"homepage": homepage}})])
    subprocess.run([*command, "--", "--locked"], check=True)

    metadata = json.loads(output("cargo", "metadata", "--format-version", "1", "--no-deps"))
    config = json.loads((root / "src-tauri/tauri.conf.json").read_text())
    arch = output("dpkg", "--print-architecture")
    bundle_dir = Path(metadata["target_directory"]) / "release/bundle/deb"
    package = bundle_dir / f"{config['productName']}_{config['version']}_{arch}.deb"
    # Without this identifier APT can reuse the installed version's description
    # when PackageKit requests details for an updated local DEB.
    description = subprocess.check_output(["dpkg-deb", "-f", package, "Description"])
    digest = hashlib.md5(description, usedforsecurity=False).hexdigest()
    with tempfile.TemporaryDirectory(dir=bundle_dir) as tmp:
        staging = Path(tmp) / "staging"
        rebuilt = Path(tmp) / package.name
        subprocess.run(["dpkg-deb", "--raw-extract", package, staging], check=True)
        with (staging / "DEBIAN/control").open("a", encoding="ascii") as control:
            control.write(f"Description-md5: {digest}\n")
        subprocess.run(["dpkg-deb", "--build", "--root-owner-group", "-Zgzip", staging, rebuilt], check=True)
        rebuilt.replace(package)
    print(package)


if __name__ == "__main__":
    main()
