"""Build independent synthetic Office fixtures or inspect their converted PDFs.

Use a new, disposable directory and run make, the Rust PDFium integration test
with RDF_VERIFY_OFFICE_IMPORT_DIR pointing there, then check. No Office automation.
"""

from __future__ import annotations

import argparse
import io
import struct
import subprocess
import zipfile
import zlib
from pathlib import Path

from docx import Document
from docx.enum.section import WD_ORIENT
from docx.opc.constants import RELATIONSHIP_TYPE
from docx.shared import Inches
from openpyxl import Workbook, load_workbook
from openpyxl.drawing.image import Image as OfficeImage
from openpyxl.styles import Font, PatternFill
from PIL import Image
from pptx import Presentation
from pptx.dml.color import RGBColor
from pptx.util import Inches as SlideInches, Pt
from pypdf import PdfReader


def check(condition, message):
    if not condition:
        raise AssertionError(message)


def png():
    """Tiny deterministic RGBA test input with a crop marker, colour and alpha."""
    def chunk(kind, body):
        return (struct.pack(">I", len(body)) + kind + body
                + struct.pack(">I", zlib.crc32(kind + body)))

    header = struct.pack(">2I5B", 96, 48, 8, 6, 0, 0, 0)
    row = (b"\0" + bytes([240, 45, 60, 255]) * 24 + bytes([24, 157, 147, 255]) * 48
           + bytes([27, 100, 172, 110]) * 24)
    return io.BytesIO(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
                      + chunk(b"IDAT", zlib.compress(row * 48)) + chunk(b"IEND", b""))


def word(path):
    doc = Document()
    section = doc.sections[0]
    section.orientation = WD_ORIENT.LANDSCAPE
    section.page_width, section.page_height = Inches(11), Inches(8.5)
    doc.add_heading("海岸觀察記錄", level=1)
    doc.add_paragraph("藍色樣本 A & B   RDF-WORD-01")
    doc.add_paragraph("這是一段用來檢查自動換行與搜尋的繁體中文。 " * 4)
    hidden = doc.add_paragraph().add_run("HIDDEN-WORD")
    hidden.font.hidden = True
    grid = doc.add_table(rows=3, cols=2)
    for row, items in zip(grid.rows, [("地點", "水溫"), ("西貢", "24.5"), ("大澳", "23.8")]):
        for cell, value in zip(row.cells, items):
            cell.text = value
    doc.add_picture(png(), width=Inches(1.75))
    doc.add_page_break()
    doc.add_heading("第二頁", level=2)
    doc.add_paragraph("Tide report RDF-WORD-02")
    doc.part.relate_to("https://example.invalid/offline", RELATIONSHIP_TYPE.HYPERLINK, is_external=True)
    doc.save(path)


def workbook(path):
    book = Workbook()
    first = book.active
    first.title = "調查表"
    first.page_setup.orientation = "landscape"
    first.append(["範圍", "數量", "合計"])
    first.append(["東區", 7, "=B2+B3"])
    first.append(["南區", 5, "=B2*B3"])
    first.append(["RDF-SHEET-01"])
    first.append(["HIDDEN-ROW"])
    first["D2"] = "HIDDEN-COLUMN"
    first.column_dimensions["D"].hidden = True
    first.row_dimensions[5].hidden = True
    for cell in first[1][:3]:
        cell.fill = PatternFill("solid", fgColor="183A61")
        cell.font = Font(bold=True, size=12, color="FFFFFF")
    first.add_image(OfficeImage(png()), "A7")
    book.create_sheet("內部").sheet_state = "hidden"
    book["內部"]["A1"] = "HIDDEN-SHEET"
    second = book.create_sheet("備註")
    second["A1"] = "RDF-SHEET-02"
    second["B1"] = "魚類"
    second["B2"] = True
    buffer = io.BytesIO()
    book.save(buffer)
    with zipfile.ZipFile(buffer) as source, zipfile.ZipFile(path, "x", zipfile.ZIP_DEFLATED) as out:
        for name in source.namelist():
            raw = source.read(name)
            if name == "xl/worksheets/sheet1.xml":
                # The cached value is deliberately different from the computed value.
                raw = raw.replace(b"<f>B2+B3</f><v></v>", b"<f>B2+B3</f><v>907</v>")
                check(b"<v>907</v>" in raw, "missing cached result")
            out.writestr(name, raw)


def deck(path):
    slides = Presentation()
    slides.slide_width = SlideInches(12)
    slides.slide_height = SlideInches(7)
    for n in (2, 1):
        slide = slides.slides.add_slide(slides.slide_layouts[6])
        title = slide.shapes.add_textbox(*map(SlideInches, (0.6, 0.4, 10.5, 0.9)))
        p = title.text_frame.paragraphs[0]
        run = p.add_run()
        run.text = f"海岸生態   RDF-SLIDE-0{n}"
        run.font.size, run.font.bold = Pt(29), True
        run.font.color.rgb = RGBColor(32, 65, 96)
        body = slide.shapes.add_textbox(*map(SlideInches, (0.6, 1.8, 5.5, 1.5)))
        body.text = "潮間帶資料\n" + ("海星" if n == 1 else "珊瑚")
        image = slide.shapes.add_picture(png(), *map(SlideInches, (7, 1.5, 3, 1.5)))
        if n == 1:
            image.crop_left = 0.25
        grid = slide.shapes.add_table(2, 2, *map(SlideInches, (0.6, 3.8, 8, 1.4))).table
        for row, values in enumerate((("地點", "潮汐"), ("香港", "3.5 m"))):
            for col, value in enumerate(values):
                grid.cell(row, col).text = value
    ids = slides.slides._sldIdLst
    ids.insert(0, ids[1])
    slides.save(path)


def make(folder):
    folder.mkdir(parents=True, exist_ok=True)
    if any(folder.glob("Import-*")):
        raise FileExistsError("Use an empty fixture directory")
    word(folder / "Import-word.docx")
    workbook(folder / "Import-sheet.xlsx")
    deck(folder / "Import-slides.pptx")
    print("Three synthetic Office fixtures written")


def render(path, page):
    cmd = ["pdftoppm", "-f", str(page), "-l", str(page), "-singlefile",
           "-cropbox", "-r", "108", "-png", str(path)]
    data = subprocess.run(cmd, timeout=30, check=True, capture_output=True).stdout
    with Image.open(io.BytesIO(data)) as image:
        return image.convert("RGB")


def verify(folder):
    doc = Document(folder / "Import-word.docx")
    check(doc.tables[0].cell(1, 0).text == "西貢", "source DOCX table")
    check(doc.sections[0].orientation == WD_ORIENT.LANDSCAPE, "source DOCX orientation")
    book = load_workbook(folder / "Import-sheet.xlsx", data_only=True)
    check(book["調查表"]["C2"].value == 907, "source XLSX cache")
    check(book["內部"].sheet_state == "hidden", "source hidden sheet")
    deck_source = Presentation(folder / "Import-slides.pptx")
    check("RDF-SLIDE-01" in deck_source.slides[0].shapes[0].text, "source PPTX order")
    cases = {
        "word": [("海岸觀察記錄", "RDF-WORD-01", "西貢", "24.5", "A & B"),
                 ("第二頁", "RDF-WORD-02")],
        "sheet": [("調查表", "RDF-SHEET-01", "東區", "907", "=B2*B3"),
                  ("RDF-SHEET-02", "備註", "魚類", "TRUE")],
        "slides": [("RDF-SLIDE-01", "海星", "香港", "3.5 m"),
                   ("RDF-SLIDE-02", "珊瑚", "香港", "3.5 m")],
    }
    for kind, expected in cases.items():
        path = folder / f"Import-{kind}.pdf"
        raw = path.read_bytes()
        reader = PdfReader(path, strict=True)
        check(len(reader.pages) == len(expected), f"{kind}: page count")
        check(not any(token in raw for token in (b"/JavaScript", b"/Launch", b"/EmbeddedFiles",
                                                b"example.invalid", b"/OpenAction")),
              f"{kind}: active content")
        for i, (page, tokens) in enumerate(zip(reader.pages, expected)):
            text = page.extract_text()
            normalized = "".join(text.split())
            for token in tokens:
                check("".join(token.split()) in normalized, f"{kind} {i + 1}: {token}")
            check("HIDDEN" not in text, f"{kind} {i + 1}: hidden text")
            check((page.mediabox.width > page.mediabox.height) == (kind != "sheet" or i == 0),
                  f"{kind} {i + 1}: orientation")
            resources = page["/Resources"]
            check(any("/ToUnicode" in entry.get_object() for entry in resources["/Font"].values()),
                  f"{kind} {i + 1}: ToUnicode")
            image = render(path, i + 1)
            hist = image.getcolors(maxcolors=1_000_000)
            check(hist is not None and sum(n for n, rgb in hist if min(rgb) < 145) > 500,
                  f"{kind} {i + 1}: blank render")
            if i == 0 or kind == "slides":
                photos = list(resources["/XObject"].values())
                check(len(photos) == 1 and "/SMask" in photos[0].get_object(), f"{kind}: alpha")
                teal = sum(n for n, (r, g, b) in hist if r < 45 and 140 < g < 170 and 132 < b < 160)
                red = sum(n for n, (r, g, b) in hist if r > 220 and g < 80 and b < 90)
                check(teal > 400, f"{kind}: image missing")
                check((red > 300) == (kind != "slides" or i == 1), f"{kind}: crop")
        print(f"{kind}: input reader, text, layout, images and both Poppler renders passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=("make", "check"))
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    (make if args.action == "make" else verify)(args.folder)
