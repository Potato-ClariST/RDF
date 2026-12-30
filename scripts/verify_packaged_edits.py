"""Verify synthetic copies saved by the Windows Picture and Paragraph cases."""

import argparse
from pathlib import Path

from PIL import Image, ImageChops
from pypdf import PdfReader

import verify_editing as text
import verify_picture_edits as art


def pages_match(source, output, edited, renderer):
    before = PdfReader(source, strict=True)
    after = PdfReader(output, strict=True)
    assert len(before.pages) == len(after.pages)
    for page, (a, b) in enumerate(zip(before.pages, after.pages), 1):
        assert a.extract_text() == b.extract_text()
        assert a.rotation == b.rotation
        for first, second in [(a.cropbox, b.cropbox), (a.mediabox, b.mediabox)]:
            assert all(abs(x - y) < 0.0001 for x, y in zip(first, second))
        if page != edited:
            assert not ImageChops.difference(renderer(source, page), renderer(output, page)).getbbox()
    return before, after


def picture(source, output):
    before, after = pages_match(source, output, 1, art.render)
    assert len(after.pages) == 2
    a, shared = art.draws(before)
    b, other = art.draws(after)
    original = art.pixels(a)
    assert original.size == (120, 80)
    expected = original.crop((11, 12, 120 - 33, 80 - 8))
    actual = art.pixels(b)
    assert actual.size == expected.size == (76, 60)
    assert actual.tobytes() == expected.tobytes()
    assert art.image_data(shared) == art.image_data(other)
    result = art.render(output)
    diff = ImageChops.difference(art.render(source), result)
    x1, y1, x2, y2 = diff.getbbox()
    assert 58 <= x1 < x2 <= 302 and 238 <= y1 < y2 <= 402
    assert result.getpixel(art.projection(0, 115, 120)) == (0, 0, 0)
    ops = after.pages[0].get_contents().operations
    transforms = [operands for operands, operator in ops if operator == b"cm"]
    assert transforms[0] == [120, 0, 0, 80, 40, 90]
    k = [76 / 120, 0, 0, 60 / 80, 11 / 120, 8 / 80]
    assert all(abs(x - y) < 1e-6 for x, y in zip(transforms[1], k))
    print(f"{output.name} passed 76 × 60 RGBA crop, placement, shared image and occlusion checks")


def paragraph(source, output):
    _, after = pages_match(source, output, 2, text.render)
    assert len(after.pages) == 4
    reference, result = text.render(source), text.render(output)
    assert reference.size == result.size
    x1, y1, x2, y2 = ImageChops.difference(reference, result).getbbox()
    assert 0.10 * result.width <= x1 < x2 < 0.55 * result.width
    assert 0.24 * result.height <= y1 < y2 < 0.33 * result.height
    scale = 120 / 72
    centres = []
    for line in (0, 1):
        baseline = 0.265 * result.height + line * 14 * 1.35 * scale
        box = (0, round(baseline - 15 * scale), round(0.6 * result.width),
               round(baseline + 3 * scale))
        ink = result.crop(box).convert("L").point(lambda x: 255 if x < 200 else 0)
        left, _, right, _ = ink.getbbox()
        centres.append((left + right) / (2 * scale))
    target = 0.11 * result.width / scale + 241 / 2
    assert max(abs(x - target) for x in centres) <= 1.25, centres
    assert abs(centres[0] - centres[1]) <= 1.25, centres
    print(f"{output.name} passed with line centres {centres} pt, no text loss and three identical pages")


def history(output, start, rect):
    """Only compare the visible page interior, excluding the toolbar and history labels."""
    def read(stage):
        with Image.open(output.with_name(f"{output.stem}-{stage}.png")) as shot:
            w, h = shot.size
            assert abs(w / h - 1280 / 850) < 0.01
            scale = w / 1280
            return shot.convert("RGB").crop(tuple(round(x * scale) for x in rect))

    undo = read("undo")
    redo = read("redo")
    assert ImageChops.difference(read(start), undo).getbbox() is None
    assert ImageChops.difference(undo, redo).getbbox() is not None
    assert ImageChops.difference(redo, read("saved")).getbbox() is None
    print(f"{output.name} page pixels returned to baseline on undo and matched redo after saving")



if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--picture", type=Path, required=True, help="Saved Picture case PDF")
    parser.add_argument("--paragraph", type=Path, required=True, help="Saved Paragraph case PDF")
    parser.add_argument("--screenshots", action="store_true", help="Check full-size Windows frames")
    args = parser.parse_args()
    picture(args.folder / "Art21" / "Input-plain-0.pdf", args.picture)
    paragraph(args.folder / "Typeset21" / "Harbour.pdf", args.paragraph)
    if args.screenshots:
        history(args.picture, "first", (216, 190, 996, 760))
        history(args.paragraph, "before", (421, 188, 787, 761))
