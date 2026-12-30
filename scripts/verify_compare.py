"""Read synthetic RDF comparison fixtures with pypdf and render the report with Poppler.

Pass a fresh RDF_VERIFY_COMPARE_DIR. Optionally pass a separate unmodified report
saved from the Windows UI while comparing Compare-original.pdf and Compare-revised.pdf.
"""
import argparse
import io
from pathlib import Path
import subprocess

from PIL import Image, ImageChops, ImageStat
from pypdf import PdfReader


def render(path, number):
    result = subprocess.run(
        ["pdftoppm", "-f", str(number), "-l", str(number), "-singlefile",
         "-r", "108", "-png", str(path)],
        capture_output=True, check=True, timeout=40,
    )
    return Image.open(io.BytesIO(result.stdout)).convert("RGB")


def color_count(image, expected):
    return sum(n for n, rgb in image.getcolors(image.width * image.height)
               if all(abs(a - b) < 8 for a, b in zip(rgb, expected)))


def check_guides(report, prefix):
    """Check rendered rails in the standard and compact Windows comparison tests."""
    def capture(state):
        with Image.open(report.parent / f"{prefix}-{state}.png") as image:
            return image.convert("RGB")

    def runs(positions, gap=1):
        spans = []
        for i in positions:
            if spans and i - spans[-1][1] <= gap:
                spans[-1][1] = i
            else:
                spans.append([i, i])
        return spans

    text = capture("text")
    w, h = text.size
    pixels = text.load()
    # Detect the four coloured columns instead of assuming a screen DPI.
    palettes = [((192, 36, 50), (0, 120, 78)), ((255, 119, 124), (69, 218, 153))]
    ys = range(int(h * .26), int(h * .87))
    xs = range(int(w * .8), int(w * .935))
    candidates = []
    for inks in palettes:
        columns = [runs(x for x in xs if any(pixels[x, y] == ink for y in ys)) for ink in inks]
        if all(len(c) == 2 for c in columns):
            candidates.append((inks, columns))
    assert len(candidates) == 1, "Expected a pair of red/green columns in each guide"
    inks, columns = candidates[0]
    assert columns[0][0][1] < columns[1][0][0] <= columns[1][0][1] < columns[0][1][0]
    assert columns[0][1][1] < columns[1][1][0]

    # The text and scan edits change both sides. Between them only the new
    # version gained a page and only the original lost one.
    document = []
    for ink, (_, whole) in zip(inks, columns):
        x = sum(whole) // 2
        bands = runs((y for y in ys if pixels[x, y] == ink), gap=max(3, h // 150))
        assert len(bands) == 3, (prefix, ink, bands)
        document.append([sum(band) / 2 for band in bands])
    old, new = document
    assert abs(old[0] - new[0]) < h * .01 and abs(old[2] - new[2]) < h * .01
    assert old[0] < new[1] < old[1] < old[2]

    for name, expected in (("moved", (False, False)), ("text", (True, True)),
                           ("added", (False, True)), ("removed", (True, False)),
                           ("scan", (True, True)), ("duplicate", (False, False))):
        frame = capture(name)
        assert frame.size == (w, h)
        pixels = frame.load()
        for (local, _), ink, present in zip(columns, inks, expected):
            # Inserted and deleted pages have an outline with a tinted centre.
            rows = [y for y in ys if any(pixels[x, y] == ink for x in range(local[0], local[1] + 1))]
            assert bool(rows) == present, (prefix, name, ink)
            if present:
                assert len(rows) >= h * .006
                if name in ("added", "removed"):
                    assert rows[-1] - rows[0] > h * .42
                elif name == "scan":
                    assert rows[0] > h * .73
                elif name == "text":
                    assert rows[-1] < h * .55
    print(f"Verified {w} × {h} local and document red/green markers on six comparison screens.")


def compare(source_dir, report, prefix=None):
    read = lambda name: PdfReader(source_dir / ("Compare-" + name + ".pdf"), strict=True)
    before, after = read("original"), read("revised")
    assert len(before.pages) == len(after.pages) == 8
    assert "240" in before.pages[1].extract_text() and "245" in after.pages[2].extract_text()
    assert not before.pages[5].extract_text() and not after.pages[6].extract_text()
    assert read("protected").is_encrypted
    summary = read("summary")
    assert len(summary.pages) == len(summary.outline) == 1
    assert summary.get_destination_page_number(summary.outline[0]) == 0
    assert summary.outline[0].title in ("比較摘要", "Summary")
    layer_a, layer_b = read("layer-before"), read("layer-after")
    assert "240" in layer_a.pages[0].extract_text() and "245" in layer_b.pages[0].extract_text()
    assert layer_a.pages[1].rotation == 0 and layer_b.pages[1].rotation == 90
    for page in (1, 2):
        pixels = [render(source_dir / f"Compare-layer-{side}.pdf", page) for side in ("before", "after")]
        assert not ImageChops.difference(*pixels).getbbox()
    proof = PdfReader(report, strict=True)
    assert len(proof.pages) == 8 and not proof.is_encrypted
    assert not set(proof.root_object).intersection(("/OpenAction", "/AA", "/AcroForm", "/Names"))
    titles = [page.extract_text() for page in proof.pages]
    names = ["Compare-original.pdf", "Compare-revised.pdf"]
    if prefix:
        variants = [f"{prefix}.pdf", f"{prefix}-new.pdf"]
        for actual, expected in zip(variants, names):
            assert Path(actual).name == actual
            assert (report.parent / actual).read_bytes() == (source_dir / expected).read_bytes()
        names = variants
    assert all(name in titles[0] for name in names)
    chinese = "文件比較報告" in titles[0]
    terms = (["移動", "文字", "新增", "相同", "刪除", "畫面", "相同"] if chinese
             else ["Moved", "Text", "Added", "Same", "Removed", "Visual", "Same"])
    assert all(term in text for term, text in zip(terms, titles[1:]))
    assert "24[0]" in titles[2] and "24[5]" in titles[2]
    assert all(("重複頁" if chinese else "Repeated") in titles[n] for n in (4, 7))
    outline = proof.outline
    assert proof.page_mode == "/UseOutlines" and len(outline) == len(proof.pages)
    assert outline[0].title == ("比較摘要" if chinese else "Summary")
    assert [proof.get_destination_page_number(b) for b in outline] == list(range(8))
    assert all(b.typ == "/Fit" for b in outline)
    assert all("/A" not in b.node and "/Dest" in b.node for b in outline)
    for number, pair in enumerate([(8, 1), (2, 3), (None, 4), (3, 5), (5, None), (6, 7), (7, 8)], 2):
        bookmark = outline[number - 1].title
        assert bookmark.startswith(f"{number-1:02}  ") and terms[number - 2] in bookmark
        assert " → ".join(str(p) if p else "–" for p in pair) in bookmark
        assert (("待覆核" if chinese else "Review needed") in bookmark) == (number in (5, 8))
        page = proof.pages[number - 1]
        assert "/Annots" not in page and "/AA" not in page
        resources = page["/Resources"]["/XObject"]
        rendered = render(report, number)
        for side, index in enumerate(pair):
            key = f"/P{side}"
            x = 32 + side * 398
            crop = rendered.crop((int(1.5 * x), 132, int(1.5 * (x + 378)), 790))
            if index is None:
                assert key not in resources and max(ImageStat.Stat(crop).stddev) < 2
                continue
            assert (f" /   {index}" in titles[number - 1] or f" / {index}" in titles[number - 1])
            image = resources[key]
            assert image["/Subtype"] == "/Image" and image["/Filter"] == "/DCTDecode"
            decoded = Image.open(io.BytesIO(image.get_data())).convert("RGB")
            source = source_dir / ("Compare-original.pdf" if side == 0 else "Compare-revised.pdf")
            page_image = render(source, index).resize(decoded.size)
            difference = ImageStat.Stat(ImageChops.difference(decoded, page_image))
            assert max(difference.mean) < 4, (number, side, difference.mean)
            expected = (212, 41, 31) if side == 0 else (0, 115, 99)
            if number in (3, 4, 6, 7):
                assert color_count(crop, expected) > 55, (number, side, "missing outline")
            if number == 3:
                assert color_count(crop.crop((301, 100, 355, 162)), expected) > 45
            if number == 7:
                assert color_count(crop.crop((300, 538, 515, 628)), expected) > 100
    assert max(ImageStat.Stat(render(report, 1)).stddev) > 8
    print("Verified 8 rendered pages and bookmark destinations, 12 source image placements, 6 change outlines and summary-only output.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("report", type=Path, nargs="?")
    parser.add_argument("--prefix", help="RunName used by verify_packaged_find.ps1 -Case Compare")
    parser.add_argument("--guides", action="store_true", help="Also check the captured red and green guides")
    args = parser.parse_args()
    if args.guides and not (args.prefix and args.report):
        parser.error("--guides requires a Windows report and --prefix")
    compare(args.source, args.report or args.source / "Compare-report.pdf", args.prefix)
    if args.guides:
        check_guides(args.report, args.prefix)
