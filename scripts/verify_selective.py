"""Read synthetic RDF selective-redaction fixtures using independent readers.

Use the empty directory passed to RDF_VERIFY_SELECT_DIR. Optionally supply a
separate selective copy generated via the UI with all six marked regions
and/or an image-only copy via --flat. The script only reads files.
pdftoppm writes its raster output to a subprocess pipe.
"""
import argparse
import collections
import csv
import io
import subprocess
from pathlib import Path

from PIL import Image, ImageChops, ImageStat
from pypdf import PdfReader
from pypdf.generic import ArrayObject, DictionaryObject, IndirectObject, StreamObject

REJECTED = {
    "/OpenAction", "/AA", "/Annots", "/AcroForm", "/ContentsAlt", "/ActualText",
    "/Thumb", "/SourceModified", "/Metadata", "/Names", "/PieceInfo", "/XFA",
    "/StructTreeRoot", "/OC", "/OCProperties", "/Properties", "/EmbeddedFiles",
    "/Prev", "/Info", "/Outlines", "/JavaScript", "/URI", "/AF", "/Action",
}
TOKENS = ("PRIVATE_", "BLOCK_", "HIDE739", "Visible header", "機密")


def render(path, page):
    result = subprocess.run(
        ["pdftoppm", "-cropbox", "-singlefile", "-r", "144", "-f", str(page),
         "-l", str(page), "-png", str(path)],
        capture_output=True, check=True, timeout=45,
    )
    return Image.open(io.BytesIO(result.stdout)).convert("RGB")


def scan(data, location):
    lower = data.lower()
    for marker in TOKENS:
        for encoding in ("utf-8", "utf-16-be", "utf-16-le"):
            raw = marker.encode(encoding)
            assert raw.lower() not in lower and raw.hex().encode() not in lower, (location, marker)


def clean_pdf(path):
    reader = PdfReader(path, strict=True)
    assert not reader.is_encrypted
    assert set(reader.root_object.keys()) == {"/Type", "/Pages"}
    assert not set(reader.trailer.keys()).intersection(REJECTED)
    raw = path.read_bytes()
    assert raw.count(b"%%EOF") == raw.count(b"startxref") == 1
    assert b"/Prev" not in raw and b"/ObjStm" not in raw
    scan(raw, path.name)
    reached = set()

    def visit(obj):
        if isinstance(obj, IndirectObject):
            ref = (obj.generation, obj.idnum)
            if ref in reached:
                return
            reached.add(ref)
            visit(obj.get_object())
        elif isinstance(obj, DictionaryObject):
            assert not set(obj).intersection(REJECTED), (path.name, set(obj).intersection(REJECTED))
            assert obj.get("/Type") not in ["/ObjStm", "/EmbeddedFile", "/Annot", "/Action"]
            assert obj.get("/Subtype") not in ["/Form", "/Widget", "/XML", "/Link"]
            if isinstance(obj, StreamObject):
                scan(obj.get_data(), (path.name, obj.get("/Subtype")))
            for value in obj.values():
                visit(value)
        elif isinstance(obj, ArrayObject):
            for value in obj:
                visit(value)
        elif isinstance(obj, bytes):
            scan(obj, path.name)
        elif isinstance(obj, str):
            assert all(m not in obj for m in TOKENS)

    visit(reader.trailer.raw_get("/Root"))
    existing = {(g, index) for g, entries in reader.xref.items() for index in entries if index}
    # The flattened writer uses a stream instead of a classic xref table.
    # It is reached from startxref, outside the page tree. Check its actual
    # offset, root and exact table length before counting it as reachable.
    start = int(raw.rsplit(b"startxref", 1)[1].split()[0])
    if not raw.startswith(b"xref", start):
        number, generation, marker = raw[start:start + 64].split()[:3]
        assert marker == b"obj"
        ref = IndirectObject(int(number), int(generation), reader)
        assert reader.xref[ref.generation][ref.idnum] == start
        table = ref.get_object()
        assert isinstance(table, StreamObject) and table["/Type"] == "/XRef"
        assert set(table) == {"/Type", "/Size", "/Index", "/W", "/Root"}
        assert table.raw_get("/Root") == reader.trailer.raw_get("/Root")
        assert table["/Index"] == [1, table["/Size"] - 1] and table["/W"] == [1, 4, 2]
        entries = table.get_data()
        assert len(entries) == 7 * (table["/Size"] - 1)
        for n in range(1, table["/Size"]):
            entry = entries[(n - 1) * 7:n * 7]
            assert entry[0] == 1 and entry[5:] == bytes(2)
            offset = int.from_bytes(entry[1:5], "big")
            assert reader.xref[0][n] == offset and raw.startswith(f"{n} 0 obj".encode(), offset)
        visit(ref)
    assert existing == reached, (path.name, "unreferenced", existing - reached)
    for i, page in enumerate(reader.pages):
        contents = page.get_contents()
        assert all(args != [3] for args, op in contents.operations if op == b"Tr")
        text = page.extract_text()
        assert all(word not in text for word in TOKENS), (path.name, i)
    return reader


def mask_rect(image, bounds, margin):
    x0, y0, x1, y1 = bounds
    return (max(0, round(x0 * image.width) - margin),
            max(0, round(y0 * image.height) - margin),
            min(image.width, round(x1 * image.width) + margin),
            min(image.height, round(y1 * image.height) + margin))


def assert_black(image, bounds):
    box = mask_rect(image, bounds, -2)
    assert max(high for low, high in image.crop(box).getextrema()) == 0, box


def verify_region(page, source, output, masks, page_number, image_key="/Background"):
    before = render(source, page_number)
    after = render(output, page_number)
    assert before.size == after.size
    images = page["/Resources"].get("/XObject", {})
    assert len(images) <= 1
    if masks:
        # Check the raw background too. Cosmetic black PDF rectangles laid
        # over a recoverable original image would fail this test.
        image = images[image_key]
        assert image["/Subtype"] == "/Image" and image["/ColorSpace"] == "/DeviceRGB"
        raw = Image.frombytes("RGB", (image["/Width"], image["/Height"]), image.get_data())
        for bounds in masks:
            assert_black(raw, bounds)
            assert_black(after, bounds)
    difference = ImageChops.difference(before, after)
    for bounds in masks:
        difference.paste((0, 0, 0), mask_rect(before, bounds, 5))
    assert max(ImageStat.Stat(difference).mean) < 5.0, (output, page_number, ImageStat.Stat(difference).mean)
    return after


def load_marks(path, count):
    masks = collections.defaultdict(list)
    with path.open(encoding="utf-8") as file:
        for page, *bounds in csv.reader(file):
            masks[int(page)].append(tuple(map(float, bounds)))
    assert sum(map(len, masks.values())) == count
    return masks


def verify(directory, optional, flattened=None):
    def paths(name):
        return directory / (name + ".pdf")

    source = paths("Selective")
    destination = optional or paths("Selective-clean")
    clean = clean_pdf(destination)
    flat_path = flattened or paths("Selective-flat")
    flat = clean_pdf(flat_path)
    original = PdfReader(source, strict=True)
    assert len(clean.pages) == len(flat.pages) == len(original.pages) == 5
    assert all(not p.extract_text() and len(p.images) == 1 for p in flat.pages)
    texts = [p.extract_text() for p in clean.pages]
    assert "KEEP" in texts[0] and "TAIL" in texts[0]
    assert "Rotated public" in texts[1] and "Public English" in texts[2]
    assert "UNTOUCHED" in texts[3] and not texts[4].strip()
    if "機密" in original.pages[2].extract_text():
        assert "公開" in texts[2] and "存檔" in texts[2], texts[2]
    operators = {op for args, op in clean.pages[0].get_contents().operations}
    assert {b"m", b"l", b"S", b"re", b"f", b"Tj"}.issubset(operators)
    # The second stroked line crosses a marked image. It can survive only as
    # sanitized display pixels. The untouched page retains all three boxes.
    assert sum(op == b"S" for _, op in clean.pages[0].get_contents().operations) == 1
    boxes = [op for args, op in clean.pages[3].get_contents().operations]
    assert boxes.count(b"re") == 3 and {b"f", b"S", b"B"}.issubset(boxes)
    masks = load_marks(directory / "Selective-marks.csv", 6)
    for n, page in enumerate(flat.pages, 1):
        assert [op for _, op in page.get_contents().operations] == [b"q", b"cm", b"Do", b"Q"]
        verify_region(page, source, flat_path, masks[n], n, "/PageImage")
    for n, page in enumerate(clean.pages, 1):
        result = verify_region(page, source, destination, masks[n], n)
        if n == 1:
            # Identical input image resources, only the left placement was marked.
            assert result.getpixel((510, 810)) == (0, 0, 0)
            assert result.getpixel((690, 810))[0] > 180
    old, new = paths("Rotations"), paths("Rotations-clean")
    masks = load_marks(directory / "Rotations-marks.csv", 4)
    rebuilt = clean_pdf(new)
    assert [p.rotation for p in PdfReader(old).pages] == [0, 90, 180, 270]
    assert len(rebuilt.pages) == 4
    for n, page in enumerate(rebuilt.pages, 1):
        text = page.extract_text()
        assert "KEEP" in text and "TAIL" in text
        assert page.rotation == 0
        assert len(masks[n]) == 1
        verify_region(page, old, new, masks[n], n)
    old, new = paths("RDF-example"), paths("RDF-example-clean")
    rebuilt = clean_pdf(new)
    assert len(rebuilt.pages) == 3
    for n, page in enumerate(rebuilt.pages, 1):
        if n == 1:
            text = page.extract_text()
            assert "binding" in text and "practical guide" not in text
        verify_region(page, old, new, [(0.02, 0.03, 0.95, 0.21)] if n == 1 else [], n)
    for name in ("Prior-revision", "Object-stream"):
        old, new = paths(name), paths(name + "-clean")
        assert (b"/Prev" if name == "Prior-revision" else b"/ObjStm") in old.read_bytes()
        rebuilt = clean_pdf(new)
        assert len(rebuilt.pages) == 2
        assert "Second page is retained" in rebuilt.pages[1].extract_text()
        for n, page in enumerate(rebuilt.pages, 1):
            verify_region(page, old, new, [(0.05, 0.04, 0.95, 0.30)] if n == 1 else [], n)
    assert PdfReader(paths("Selective-password"), strict=True).is_encrypted
    assert "/AcroForm" in PdfReader(paths("Selective-signature")).root_object
    print("Verified 16 rebuilt pages and 5 flattened pages, 19 image masks, all four rotations, "
          "searchable text, visible vectors, shared image placement and both object graphs.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("output", nargs="?", type=Path)
    parser.add_argument("--flat", type=Path, help="image-only desktop export of Selective.pdf")
    args = parser.parse_args()
    verify(args.directory, args.output, args.flat)
