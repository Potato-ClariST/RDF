"""Check RDF_VERIFY_FIND fixtures with pypdf, Pillow and Poppler at 120 dpi.

Run "python scripts/verify_find.py <folder> --chinese" after the Windows
integration test. The optional --renders path keeps copies for visual review.
"""
import argparse
from pathlib import Path
import re
import struct

from PIL import Image, ImageChops, ImageDraw
from pypdf import PdfReader

from verify_editing import render

FIRST = [(70, 222, 129), (128, 65, 204), (222, 92, 11), (23, 148, 171),
         (217, 23, 46), (0, 136, 87), (255, 106, 168)]
SECOND = [(255, 106, 168), (217, 23, 46), (0, 136, 87), (128, 65, 204),
          (0, 76, 190), (222, 92, 11), (55, 190, 255)]
KINDS = ["Highlight", "Underline", "StrikeOut", "Square", "Circle", "Ink", "Text"]


def save_view(image, folder, stem, number):
    if folder:
        folder.mkdir(parents=True, exist_ok=True)
        image.save(folder / f"{stem}-{number}.png")


def styles(page):
    """Compare font identity, point size, fill and placement for the visible test rows."""
    fonts = page["/Resources"]["/Font"]
    result = []
    matrix, color, face = (), (0, 0, 0), None
    for args, op in page.get_contents().operations:
        if op == b"Tf":
            face = (fonts[args[0]]["/BaseFont"], float(args[1]))
        elif op == b"Tm":
            matrix = tuple(round(float(v), 2) for v in args)
        elif op == b"rg":
            color = tuple(round(float(v) * 255) for v in args)
        elif op in (b"TJ", b"Tj"):
            result.append((face, color, matrix))
    return result


def check_find(folder, views, chinese):
    # Each number is the zero-based occurrence within the corresponding page.
    first_four = {0, 1, 2, 3}
    cases = [
        ("Before", "One", {1: {1}}),
        ("Before", "OnePage", {3: first_four}),
        ("Before", "Subset", {1: {0, 1, 3}, 3: first_four}),
        ("Before", "All", {1: first_four, 3: first_four}),
        ("Limited", "LimitedAfter", {1: first_four}),
    ]
    if chinese:
        cases.append(("Chinese", "ChineseAfter", {1: {0}}))
    sources = {}
    for src, stem, targets in cases:
        before, after = folder / f"{src}.pdf", folder / f"{stem}.pdf"
        original, updated = PdfReader(before), PdfReader(after)
        assert len(original.pages) == len(updated.pages) == 3
        cjk = src == "Chinese"
        term, replacement = ("星期一", "星期五") if cjk else ("Monday", "Friday")
        for n, (old, new) in enumerate(zip(original.pages, updated.pages), 1):
            key = (src, n)
            if key not in sources:
                sources[key] = render(before, n)
                save_view(sources[key], views, src, n)
            initial, current = sources[key], render(after, n)
            save_view(current, views, stem, n)
            matches = iter(range(20))
            changed = targets.get(n, set())
            expected = re.sub(term, lambda m: replacement if next(matches) in changed
                              else m[0], old.extract_text(), flags=re.I)
            assert new.extract_text() == expected, (stem, n, new.extract_text())
            # PDFium and lopdf use different decimal text for the same f32.
            # Compare the actual binary coordinates and also every page image.
            assert struct.pack("!4f", *old.mediabox) == struct.pack("!4f", *new.mediabox)
            assert old.rotation == new.rotation
            assert styles(old)[:5] == styles(new)[:5], (stem, n, "style")
            if cjk:
                assert styles(old) == styles(new), (stem, n, "Chinese style")
            diff = ImageChops.difference(initial, current)
            if not changed:
                assert diff.getbbox() is None, (stem, n, "untouched page changed")
                continue
            assert diff.getbbox(), (stem, n, "missing visual change")
            # The clipped word, hidden word, side label and other rows must
            # keep their original pixels, even on a page with changed lines.
            bounds = ([(145, 989, 191, 1036)] if cjk else [
                (90, 307, 548, 352), (90, 307, 548, 352),
                (90, 498, 545, 546), (90, 733, 545, 785)])
            for rect in {bounds[i] for i in changed}:
                assert diff.crop(rect).getbbox(), (stem, n, rect)
                ImageDraw.Draw(diff).rectangle(rect, fill=0)
            assert not diff.getbbox(), (stem, n, "change outside target", diff.getbbox())
        print(f"{stem} passed text, styles and all three page images")


def check_colors(folder, views):
    source = folder / "ColorSource.pdf"
    original = PdfReader(source)
    initial = render(source, 2)
    save_view(initial, views, "ColorSource", 2)
    geometry = []
    for stem, expected in [("Colors", FIRST), ("Recolored", SECOND)]:
        path = folder / f"{stem}.pdf"
        pdf = PdfReader(path)
        assert len(pdf.pages) == len(original.pages)
        for i, page in enumerate(pdf.pages):
            assert page.extract_text() == original.pages[i].extract_text()
            if i != 1:
                assert ImageChops.difference(render(source, i+1), render(path, i+1)).getbbox() is None
        page = pdf.pages[1]
        image = render(path, 2)
        save_view(image, views, stem, 2)
        marks = [a.get_object() for a in page["/Annots"]]
        assert [m["/Subtype"] for m in marks] == ["/" + s for s in KINDS]
        assert marks[-1]["/Contents"] == "確認時間"
        assert float(marks[0]["/CA"]) == 0.52
        state = marks[0]["/AP"]["/N"]["/Resources"]["/ExtGState"]["/Tint"]
        assert state["/BM"] == "/Multiply" and float(state["/ca"]) == 0.52
        coords = [(m["/Rect"], m.get("/QuadPoints"), m.get("/InkList")) for m in marks]
        if geometry:
            assert geometry == coords, "geometry changed on recolour"
        geometry = coords
        outside = ImageChops.difference(initial, image)
        for n, (mark, rgb) in enumerate(zip(marks, expected)):
            assert tuple(round(float(v)*255) for v in mark["/C"]) == rgb, (stem, n)
            left, bottom, right, top = (float(v) * 120 / 72 for v in mark["/Rect"])
            rect = (int(left)-3, int(image.height-top)-3,
                    int(right)+4, int(image.height-bottom)+4)
            # Multiply over the white test page, with enough solid pixels
            # inside each shape to distinguish a tint from antialiasing.
            target = tuple(255*.48 + c*.52 for c in rgb) if n == 0 else rgb
            colors = image.crop(rect).getcolors(maxcolors=1000000)
            hits = sum(k for k, pixel in colors
                       if max(abs(a-b) for a, b in zip(pixel, target)) <= 3)
            assert hits >= 12, (stem, KINDS[n], hits)
            ImageDraw.Draw(outside).rectangle(rect, fill=0)
        assert not outside.getbbox(), (stem, "unrelated pixels", outside.getbbox())
        print(f"{stem} passed all seven colours, geometry, opacity and page pixels")


def two_pages_visible(frame):
    """Find a strip of canvas between the schedule's white paper margins."""
    with Image.open(frame) as capture:
        image = capture.convert("RGB")
    width, height = image.size
    canvas = image.getpixel((int(width * 0.3), height // 2))
    paper = (255, 255, 255)
    # Sample across both page margins, away from the sidebar and page edges.
    columns = [int(width * x) for x in (0.49, 0.54, 0.59, 0.64)]

    def matches(y, colour):
        return all(image.getpixel((x, y)) == colour for x in columns)

    delta = height // 28
    return canvas != paper and any(
        matches(y, canvas) and matches(y - delta, paper) and matches(y + delta, paper)
        for y in range(height * 2 // 5, height * 4 // 5)
    )


def check_package(folder, prefix):
    """Validate the PDFs saved by verify_packaged_find.ps1 with a shared prefix."""
    source = Path(__file__).resolve().parents[1] / "tests" / "fixtures" / "schedule.pdf"
    for stage in ("first", "transition", "single"):
        shot = folder / f"{prefix}Scroll-{stage}.png"
        assert two_pages_visible(shot) == (stage == "transition"), (shot, "page boundary")
    print("Wheel crossed between the first two sheets in the default view")
    images = [render(source, page) for page in range(1, 4)]
    original = [page.extract_text() for page in PdfReader(source).pages]
    for case in ("Batch", "One", "Color", "SavedColor", "Scroll"):
        path = folder / f"{prefix}{case}.pdf"
        pages = PdfReader(path).pages
        target = original.copy()
        if case == "Batch":
            target = [t.replace("Monday", "Friday") for t in original]
        elif case == "One":
            target[0] = target[0].replace("/ Monday at", "/ Friday at")
        assert len(pages) == 3 and [p.extract_text() for p in pages] == target, case
        for i, page in enumerate(pages):
            marks = [obj.get_object() for obj in page.get("/Annots", [])]
            visual = render(path, i + 1)
            diff = ImageChops.difference(images[i], visual)
            if i == 0 and case in ("Color", "SavedColor"):
                assert len(marks) == 1 and marks[0]["/Subtype"] == "/Highlight"
                assert tuple(round(float(c) * 255) for c in marks[0]["/C"]) == FIRST[0]
                assert diff.getbbox(), case
                x, y, right, top = [float(c) for c in marks[0]["/Rect"]]
                assert abs(x - 65) < 5 and abs(right - 129) < 7 and y <= 465 <= top
                area = (int(x * 120 / 72) - 4, int(visual.height - top * 120 / 72) - 4,
                        int(right * 120 / 72) + 4, int(visual.height - y * 120 / 72) + 4)
                ImageDraw.Draw(diff).rectangle(area, fill=0)
                assert diff.getbbox() is None, (case, "pixels beyond the highlight")
            else:
                assert not marks, (case, i)
                assert bool(diff.getbbox()) == (target[i] != original[i]), (case, i)
        print(f"{case} passed packaged PDF checks")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--renders", type=Path)
    parser.add_argument("--chinese", action="store_true")
    parser.add_argument("--packaged-prefix", help="Verify Windows UI Automation outputs only")
    args = parser.parse_args()
    if args.packaged_prefix:
        check_package(args.folder, args.packaged_prefix)
        return
    check_find(args.folder, args.renders, args.chinese)
    check_colors(args.folder, args.renders)


if __name__ == "__main__":
    main()
