"""Read only the synthetic files emitted by RDF_VERIFY_PRIVACY_DIR.

Usage: python -B scripts/verify_privacy.py target/privacy17-cases
Requires pypdf, Pillow, and Poppler pdftoppm.
"""

from __future__ import annotations

import io
import subprocess
import sys
from pathlib import Path

from PIL import Image
from pypdf import PdfReader
from pypdf.generic import ArrayObject, DictionaryObject, IndirectObject, StreamObject

TAGS = {
    "info": (b"PRIVATE_CURRENT_INFO",),
    "xmp": (b"PRIVATE_XMP_PACKET",),
    "files": (
        b"PRIVATE_ATTACHMENT_BYTES",
        b"PRIVATE_ATTACHMENT_NAME",
        b"PRIVATE_ATTACHMENT_PIN",
        b"PRIVATE_ATTACHMENT_REPLY",
        b"PRIVATE_ATTACHMENT_POPUP",
    ),
    "layers": (b"PRIVATE_IMAGE01", b"PRIVATE_LAYER_TEXT", b"PRIVATE_LAYER_NAME"),
    "history": (b"PRIVATE_UNUSED_STREAM", b"PRIVATE_UNUSED_OBJECT", b"PRIVATE_OLD_REVISION"),
}

CASES = {
    "full": set(TAGS),
    "properties": {"history", "info", "xmp"},
    "attachments": {"history", "files"},
    "layers": {"history", "layers"},
    "history": {"history"},
    "preserved": {"history", "info", "xmp", "files"},
}


def checked(condition, message):
    if not condition:
        raise AssertionError(message)


def inspect(path, source=False):
    raw = path.read_bytes()
    pdf = PdfReader(io.BytesIO(raw), strict=True)
    checked(len(pdf.pages) == 2 and not pdf.is_encrypted, f"{path.name}: page count")
    checked((b"/Prev" in raw) == source, f"{path.name}: trailer history")
    checked(raw.count(b"%%EOF") == (2 if source else 1), f"{path.name}: revisions")
    work = [pdf.trailer]
    seen = set()
    decoded = []
    while work:
        item = work.pop()
        if isinstance(item, IndirectObject):
            key = (item.idnum, item.generation)
            if key not in seen:
                seen.add(key)
                work.append(item.get_object())
        elif isinstance(item, DictionaryObject):
            if isinstance(item, StreamObject):
                decoded.append(item.get_data())
            work.extend(item.values())
        elif isinstance(item, ArrayObject):
            work.extend(item)
        elif isinstance(item, str):
            decoded.append(item.encode("utf-8"))
        elif isinstance(item, bytes):
            decoded.append(item)
    # Also decode inactive streams. A removed reference alone is insufficient.
    allocated = {
        (number, generation)
        for generation, xref in pdf.xref.items()
        for number, offset in xref.items()
        if number > 0 and offset > 0 and generation != 65535
    }
    for number, generation in allocated - seen:
        obj = IndirectObject(number, generation, pdf).get_object()
        if isinstance(obj, StreamObject):
            decoded.append(obj.get_data())
    checked(len(allocated - seen) == (2 if source else 0), f"{path.name}: unreachable objects")
    return pdf, b"\n".join([raw, *decoded])


def render(path, page, omit_icons):
    cmd = ["pdftoppm", "-singlefile", "-cropbox", "-png", "-r", "144",
           "-f", str(page), "-l", str(page)]
    if omit_icons:
        cmd.append("-hide-annotations")
    result = subprocess.run([*cmd, str(path)], capture_output=True, check=True, timeout=30)
    with Image.open(io.BytesIO(result.stdout)) as image:
        return image.size, image.convert("RGB").tobytes()


def text(pdf):
    # pypdf intentionally includes text operators in hidden OCG blocks.
    return [page.extract_text().split() for page in pdf.pages]


def verify(directory):
    source = directory / "Privacy-source.pdf"
    original, data = inspect(source, source=True)
    for tag in sum(TAGS.values(), ()):
        checked(tag in data, f"source lacks {tag!r}")
    expected_text = text(original)
    checked("Visible" in expected_text[0] and "Second" in expected_text[1], "sample text")
    for case, removed in CASES.items():
        path = directory / f"Privacy-{case}.pdf"
        baseline = directory / "Privacy-complex.pdf" if case == "preserved" else source
        pdf, data = inspect(path)
        for category, tags in TAGS.items():
            for tag in tags:
                checked((tag in data) == (category not in removed), f"{path.name}: {tag!r}")
        for token in (b"Visible header", b"Preserve this text", b"Visible note",
                      b"keep-destination", b"Second page is retained"):
            checked(token in data, f"{path.name}: lost {token!r}")
        checked(("/Info" in pdf.trailer) == ("info" not in removed), f"{case}: Info")
        root = pdf.trailer["/Root"]
        checked(("/Metadata" in root) == ("xmp" not in removed), f"{case}: XMP")
        checked(("/OCProperties" in root) == ("layers" not in removed), f"{case}: config")
        checked(("keep-destination" in pdf.named_destinations), f"{case}: names")
        checked(bool(pdf.attachments) == ("files" not in removed), f"{case}: files")
        checked(len(pdf.pages[0]["/Annots"]) == (1 if "files" in removed else 4),
                f"{case}: annotations")
        expected = [words.copy() for words in expected_text]
        if "layers" in removed:
            expected[0].remove("PRIVATE_LAYER_TEXT")
        checked(text(pdf) == expected, f"{case}: extracted text changed")
        for page in (1, 2):
            omit_icons = "files" in removed
            checked(render(path, page, omit_icons) == render(baseline, page, omit_icons),
                    f"{case}: page {page} changed at 144 dpi")
        print(f"{case}: marker audit, reachability, text and both pages passed")
    # Inspect the encryption flag only. The Rust integration test checks the
    # editor's refusal after an authorized open of this synthetic fixture.
    protected = (directory / "Privacy-protected.pdf").read_bytes()
    signed = PdfReader(directory / "Privacy-signature-placeholder.pdf", strict=True)
    checked(b"/Encrypt" in protected, "missing encryption dictionary")
    checked(signed.trailer["/Root"]["/AcroForm"]["/Fields"][0].get_object()["/FT"] == "/Sig",
            "signature placeholder")
    print("Synthetic restricted inputs contain the encryption and signature markers.")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Pass the directory containing the generated samples")
    verify(Path(sys.argv[1]))
