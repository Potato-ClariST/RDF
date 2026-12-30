"""Read the isolated, generated Bay fixtures. Never launch Office or a GUI."""
import hashlib
from io import BytesIO
from pathlib import Path
import posixpath
import subprocess
from xml.etree import ElementTree as ET
from zipfile import ZipFile

import docx
from PIL import Image
import openpyxl
from pptx import Presentation
from pptx.enum.shapes import MSO_SHAPE_TYPE
from pypdf import PdfReader

import argparse

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("folder", type=Path, help="Folder with Bay.pdf and its three exported documents")
FIX = parser.parse_args().folder
PDF = FIX / "Bay.pdf"
TITLE = "城市與海岸"
LABEL = "Harbour study <east> & islands"
ROWS = [["Site", "Depth", "Status"], ["East", "12 m", "Clear"], ["Bay", "08 m", "=1+1"]]
PROHIBITED = ["OCR_PRIVATE", "COVERED_PRIVATE", "OUTSIDE_CROP"]
SHA = hashlib.sha256(PDF.read_bytes()).hexdigest()
source = PdfReader(PDF)
assert len(source.pages) == 7
assert [p.rotation for p in source.pages] == [0, 90, 180, 270, 90, 0, 0]
assert all(TITLE in p.extract_text() for p in source.pages[:4])
assert all(any(token in p.extract_text() for p in source.pages) for token in PROHIBITED)
print("PDF", SHA, "7 pages, all four rotations, crop, CJK and hidden sentinel tokens confirmed")


def reference(page):
    output = subprocess.run(["pdftoppm", "-f", str(page), "-l", str(page), "-singlefile",
                             "-r", "144", "-cropbox", "-png", str(PDF)],
                            check=True, capture_output=True)
    return Image.open(BytesIO(output.stdout)).convert("RGB")


def compare(image, original, offset=(0, 0)):
    # Compare uniform interior samples to Poppler. Independent anti-aliasing
    # kernels can differ on narrow line transitions and region boundaries.
    count = close = 0
    x0, y0 = offset
    for y in range(10, image.height-10, 17):
        for x in range(10, image.width-10, 17):
            ref = original.getpixel((x+x0, y+y0))
            if any(original.getpixel((x+x0+dx, y+y0+dy)) != ref
                   for dx, dy in ((-4, 0), (4, 0), (0, -4), (0, 4))):
                continue
            count += 1
            if all(abs(a-b) <= 3 for a, b in zip(image.getpixel((x,y)), ref)):
                close += 1
    assert count > 100 and close / count > .995, (count, close)
    return count, close


refs = [reference(p) for p in (1, 5, 6)]
assert refs[0].size == (1120, 1440)
assert refs[1].size == (1440, 1120)
assert refs[2].size == (1120, 1440)


def inspect(path):
    with ZipFile(path) as archive:
        names = set(archive.namelist())
        assert len(names) == len(archive.namelist()) and archive.testzip() is None
        assert "_rels/.rels" in names and "[Content_Types].xml" in names
        defaults = ET.fromstring(archive.read("[Content_Types].xml"))
        parts = {x.attrib["PartName"].lstrip("/") for x in defaults if "PartName" in x.attrib}
        assert parts == {n for n in names if n.endswith(".xml") and n != "[Content_Types].xml"}, parts ^ names
        rels = images = checked = matched = 0
        for name in names:
            assert not (name.startswith("/") or ".." in name or "vba" in name.lower())
            data = archive.read(name)
            if name.endswith(".png"):
                images += 1
                pic = Image.open(BytesIO(data)).convert("RGB")
                index = int(Path(name).stem.removeprefix("image"))
                if index <= 4:
                    assert abs(pic.width - 960) <= 2 and abs(pic.height - 360) <= 2
                    counts = compare(pic, refs[0], (80, 308))
                else:
                    assert pic.size == refs[index-4].size
                    counts = compare(pic, refs[index-4])
                checked += counts[0]
                matched += counts[1]
                continue
            root = ET.fromstring(data)
            assert all(t.encode() not in data for t in PROHIBITED), name
            if name.endswith(".rels"):
                source = posixpath.dirname(posixpath.dirname(name))
                used = set()
                for edge in root:
                    rels += 1
                    assert edge.attrib["Id"] not in used
                    used.add(edge.attrib["Id"])
                    assert edge.get("TargetMode") is None
                    target = posixpath.normpath(posixpath.join(source, edge.attrib["Target"]))
                    assert target in names, target
            else:
                assert name.endswith(".xml")
                assert not any(e.tag.split("}")[-1] in {"f", "externalLink", "hyperlink", "oleObject", "fldSimple", "instrText"} for e in root.iter())
        assert images == 6
        print(path.name, path.stat().st_size, "bytes,", rels, "internal relations, 6 images,",
              f"{matched}/{checked} Poppler colour samples within 3/255")


for ext in ("docx", "xlsx", "pptx"):
    inspect(PDF.with_suffix("." + ext))

document = docx.Document(PDF.with_suffix(".docx"))
paragraphs = [p.text for p in document.paragraphs]
assert paragraphs.count(TITLE) == paragraphs.count(LABEL) == 4
assert len(document.tables) == 4 and len(document.sections) == 7
assert len(document.inline_shapes) == 6
for t in document.tables:
    assert [[c.text for c in r.cells] for r in t.rows] == ROWS
document.tables[0].cell(1, 0).text = "Editable"
assert document.tables[0].cell(1, 0).text == "Editable"
print("python-docx: 7 sections, editable paragraphs, 4 editable native tables, 6 pictures")

book = openpyxl.load_workbook(PDF.with_suffix(".xlsx"), data_only=False)
assert book.sheetnames == [f"第 {n} 頁" for n in range(1,8)]
assert sum(len(s._images) for s in book.worksheets) == 6
for s in book.worksheets[:4]:
    rows = [list(r) for r in s.values]
    assert [TITLE, None, None] in rows and [LABEL, None, None] in rows
    assert all(r in rows for r in ROWS)
    assert all(c.data_type != "f" and c.hyperlink is None for row in s for c in row)
    c = next(c for row in s for c in row if c.value == "=1+1")
    assert c.data_type == "s"
    c.value = "Editable"
    assert c.value == "Editable"
print("openpyxl: 7 sheets, all 36 table cells, 6 pictures, formulas stored as inert strings")

slides = Presentation(PDF.with_suffix(".pptx"))
assert len(slides.slides) == 7
assert sum(shape.shape_type == MSO_SHAPE_TYPE.PICTURE for s in slides.slides for shape in s.shapes) == 6
for i in range(4):
    shapes = slides.slides[i].shapes
    text = [p.text for p in shapes if p.has_text_frame]
    assert TITLE in text and LABEL in text
    table, = [p.table for p in shapes if p.has_table]
    assert [[c.text for c in row.cells] for row in table.rows] == ROWS
    table.cell(1, 0).text = "Editable"
    assert table.cell(1, 0).text == "Editable"
    assert all(s.left >= 0 and s.top >= 0 and s.left+s.width <= slides.slide_width+2
               and s.top+s.height <= slides.slide_height+2 for s in shapes)
print("python-pptx: 7 slides, editable text boxes, 4 native tables, 6 pictures")
assert hashlib.sha256(PDF.read_bytes()).hexdigest() == SHA
print("PASS, original sample unchanged. Structural checks only. No Office program executed.")
