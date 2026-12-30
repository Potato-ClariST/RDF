"""Independently check RDF_VERIFY_OPTIMIZE_DIR with pypdf and Poppler.

The optional second argument lets the same checks run on a copy saved by
the Windows application using the default 150 DPI and JPEG quality 82.
"""

import argparse
import hashlib
from io import BytesIO
from pathlib import Path
import subprocess

from PIL import Image, ImageChops, ImageStat
from pypdf import PdfReader


def render(path, page):
    result = subprocess.run(
        ["pdftoppm", "-f", str(page), "-l", str(page), "-r", "120",
         "-cropbox", "-singlefile", "-png", str(path)],
        capture_output=True, check=True, timeout=45,
    )
    with Image.open(BytesIO(result.stdout)) as image:
        return image.convert("RGB")


def digest(path):
    return hashlib.sha256(path.read_bytes()).digest()


def unchanged(original, candidate):
    for key in ("/Width", "/Height", "/BitsPerComponent", "/ColorSpace"):
        assert original[key] == candidate[key]
    assert original.get_data() == candidate.get_data()


def verify(source, output):
    hashes = [digest(path) for path in (source, output)]
    assert 0 < output.stat().st_size < source.stat().st_size
    a = PdfReader(source, strict=True)
    b = PdfReader(output, strict=True)
    assert len(a.pages) == len(b.pages) == 5
    assert a.metadata == b.metadata
    assert a.get_fields()["Station"]["/V"] == b.get_fields()["Station"]["/V"] == "FIELD_KEEP"
    assert a.attachments["sample.txt"] == b.attachments["sample.txt"] == [b"ATTACHMENT_KEEP"]
    assert a.root_object["/Metadata"].get_data() == b.root_object["/Metadata"].get_data()
    shared = set()
    for i, (p, q) in enumerate(zip(a.pages, b.pages), 1):
        assert p.extract_text() == q.extract_text()
        assert p.rotation == q.rotation == (i - 1) % 4 * 90
        assert p.cropbox == q.cropbox and p.mediabox == q.mediabox
        assert len(p["/Annots"]) == len(q["/Annots"])
        for prev, current in zip(p["/Annots"], q["/Annots"]):
            left, right = prev.get_object(), current.get_object()
            for key in ("/Subtype", "/Contents", "/Rect", "/T", "/V"):
                assert left.get(key) == right.get(key)
            if "/A" in left:
                assert left["/A"].get("/URI") == right["/A"].get("/URI")
        orig = p["/Resources"]["/XObject"]
        small = q["/Resources"]["/XObject"]
        unchanged(orig["/Shared"], small["/Shared"])
        shared.add(small["/Shared"].indirect_reference.idnum)
        if i == 5:
            unchanged(orig["/Badge"], small["/Badge"])
            unchanged(orig["/Badge"]["/SMask"], small["/Badge"]["/SMask"])
        else:
            assert f"OCR_KEEP_0{i}" in q.extract_text()
            for dimension in ("/Width", "/Height"):
                assert 0 < small["/Coast"][dimension] < orig["/Coast"][dimension]
            assert small["/Coast"]["/ColorSpace"] == orig["/Coast"]["/ColorSpace"]
        x, y = render(source, i), render(output, i)
        assert x.size == y.size
        delta = ImageChops.difference(x, y)
        mean = sum(ImageStat.Stat(delta).mean) / 3
        if i < 5:
            assert 0 < mean < 6, (i, mean)
        else:
            assert delta.getbbox() is None
        print(f"Page {i} rotated {p.rotation} degrees, mean absolute RGB change {mean:.5f}")
    assert len(shared) == 1
    assert hashes == [digest(path) for path in (source, output)]
    print(f"{source.stat().st_size} to {output.stat().st_size} bytes, "
          "all pages, text, annotations, form value and shared artwork checked")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("output", type=Path, nargs="?")
    args = parser.parse_args()
    verify(args.folder / "Harbour.pdf", args.output or args.folder / "Harbour-optimized.pdf")
