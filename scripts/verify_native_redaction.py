"""Read the disposable copy saved by verify_packaged_find.ps1 -Case Selective.

Pass the same TestFolder and RunName used to capture the Windows screenshots.
Requires pypdf, Pillow and pdftoppm, as in verify_selective.py. Reads files only.
"""

import argparse
import hashlib
from pathlib import Path
import re
if __package__:
    from .verify_selective import clean_pdf, verify_region
else:
    from verify_selective import clean_pdf, verify_region


def check(fixture_path: Path, source: Path, output: Path) -> None:
    if not __debug__:
        raise RuntimeError("Assertions must be enabled")
    fixture = fixture_path.read_bytes()
    assert b"/Prev" in fixture and b"PRIVATE_" in fixture
    assert source.read_bytes() == fixture, "The disposable input changed"
    reader = clean_pdf(output)
    assert len(reader.pages) == 2
    assert "Preserve this text" in reader.pages[0].extract_text()
    assert "Second page is retained" in reader.pages[1].extract_text()
    # Check both the decoded image and the rendered page. A cosmetic black
    # overlay over a recoverable source image must fail this check.
    mask = (0.05, 0.04, 0.95, 0.30)
    verify_region(reader.pages[0], source, output, [mask], 1)
    verify_region(reader.pages[1], source, output, [], 2)
    print("Two pages verified. Header removed, text retained, private markers absent.")
    print(output.name, "SHA-256", hashlib.sha256(output.read_bytes()).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("test_folder", type=Path, metavar="TestFolder")
    parser.add_argument("run", metavar="RunName")
    args = parser.parse_args()
    run = args.run
    if not re.fullmatch("[a-zA-Z0-9-]+", run):
        parser.error("Invalid test name")
    root = args.test_folder.resolve()
    fixture = root / "Select26full" / "Prior-revision.pdf"
    work = root / run
    original = work / f"{run}.pdf"
    saved = work / f"{run}-redacted.pdf"
    if any(p.resolve() != p or not p.is_file() for p in (fixture, original, saved)):
        parser.error("Expected the local fixture and two PDFs in the test directory")
    check(fixture, original, saved)
