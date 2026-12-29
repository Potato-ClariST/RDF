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


def notices(tar, url):
    sections = [
        f"PDFium chromium/{VERSION} | {url.rsplit('/', 1)[1]}",
        url,
        "This software is based in part on the work of the Independent JPEG Group.",
        "Portions of this software are based in part on the work of the FreeType Project (www.freetype.org). All rights reserved.",
    ]
    for member in sorted(tar.getmembers(), key=lambda m: m.name):
        if member.isfile() and "licen" in member.name.lower():
            data = tar.extractfile(member).read()
            try:
                text = data.decode("utf8")
            except UnicodeDecodeError:
                text = data.decode("latin1")  # FreeType 7763 notice
            body = "\n".join(line.rstrip() for line in text.splitlines()).strip()
            sections.extend(["", f"===== {member.name} =====", body])
    return "\n".join(sections) + "\n"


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
            licenses = notices(tar, url)
            (args.destination / "PDFium-LICENSE.txt").write_text(licenses, encoding="utf8", newline="\n")
            if system == "Windows":
                reviewed = Path(__file__).resolve().parents[1] / "PDFium-LICENSE.txt"
                if reviewed.read_text("utf8") != licenses:
                    raise SystemExit("Update the reviewed PDFium notices from the verified archive")
            member = next(m for m in tar.getmembers() if Path(m.name).name == binary and m.isfile())
            with tar.extractfile(member) as source, (args.destination / binary).open("wb") as target:
                shutil.copyfileobj(source, target)
    print(f"PDFium {VERSION} installed in {args.destination}")


if __name__ == "__main__":
    main()
