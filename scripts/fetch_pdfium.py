"""Fetch the exact PDFium build and verify it before extracting the runtime."""

import argparse
import hashlib
import platform
import shutil
import tarfile
import tempfile
import urllib.request
from pathlib import Path


VERSION = "7763"
PACKAGES = {
    ("Windows", "x64"): ("win-x64", "45c4cc5d052ef8ec6380b946b548a76100f4675e38362000a4c732e16d5e8eda"),
    ("Linux", "x64"): ("linux-x64", "e3f0c66b2daad710cb6c8edd4a8c45c8902995e359dc0775917fc16e2e56349d"),
    ("Linux", "arm64"): ("linux-arm64", "1518d09bbf09a1bef27a6f93656d95b55bd22bcaecda597679e05f4e82c5fbfa"),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path, nargs="?", default=Path(".rdf-runtime"))
    args = parser.parse_args()
    system = platform.system()
    arch = {"amd64": "x64", "x86_64": "x64", "aarch64": "arm64", "arm64": "arm64"}.get(platform.machine().lower())
    package = PACKAGES.get((system, arch))
    if not package:
        parser.error(f"No pinned runtime for {system} {platform.machine()}")
    asset, expected_hash = package
    url = f"https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/{VERSION}/pdfium-{asset}.tgz"
    binary = "pdfium.dll" if system == "Windows" else "libpdfium.so"
    with tempfile.TemporaryFile() as archive, urllib.request.urlopen(url, timeout=60) as response:
        shutil.copyfileobj(response, archive)
        archive.seek(0)
        if hashlib.file_digest(archive, "sha256").hexdigest() != expected_hash:
            raise SystemExit("PDFium archive checksum mismatch")
        archive.seek(0)
        with tarfile.open(fileobj=archive, mode="r:gz") as tar:
            args.destination.mkdir(parents=True, exist_ok=True)
            wanted = {binary: binary, "LICENSE": "PDFium-LICENSE.txt"}
            for name, output in wanted.items():
                member = next(m for m in tar.getmembers() if Path(m.name).name == name and m.isfile())
                with tar.extractfile(member) as source, (args.destination / output).open("wb") as target:
                    shutil.copyfileobj(source, target)
    print(f"PDFium {VERSION} installed in {args.destination}")


if __name__ == "__main__":
    main()
