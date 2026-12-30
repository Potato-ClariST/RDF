"""Check Windows OCR through RDF's real worker, then verify the saved PDFs independently.

Requires the Windows en-US and zh-TW OCR packs, Segoe UI and Microsoft JhengHei,
PDFium, Python with Pillow, reportlab and pypdf, and pdftoppm on PATH.
"""
import argparse
from io import BytesIO
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from PIL import Image, ImageChops, ImageDraw, ImageFont
from pypdf import PdfReader, PdfWriter, Transformation
from pypdf.generic import RectangleObject
from reportlab.lib.utils import ImageReader
from reportlab.pdfgen.canvas import Canvas


REPO = Path(__file__).resolve().parents[1]
EN = "Project Archive"
ZH = "繁體中文文件"
ANGLES = (0, 90, 180, 270)
SKEW = (4.0, -4.0)
ORDER_TILT = (1.15, -0.85)


def make_archive(root):
    pdf = Canvas(str(root / "Archive.pdf"), pagesize=(600, 800), invariant=1)
    for zh in (False, True):
        scan = Image.new("RGB", (1800, 2400), "white")
        draw = ImageDraw.Draw(scan)

        def text(x, y, en, ch, size=59, bold=False, color="#1C263D"):
            names = ("msjh.ttc", "msjhbd.ttc") if zh else ("segoeui.ttf", "segoeuib.ttf")
            font = ImageFont.truetype(str(Path(os.environ["WINDIR"]) / "Fonts" / names[bold]), size)
            draw.text((x, y), ch if zh else en, font=font, fill=color)

        draw.rectangle((150, 147, 232, 168), fill="#0649AF")
        text(150, 245, "FIELD NOTES    /    2026", "檔案紀錄    /    2026", 47, True, "#0649AF")
        text(150, 383, EN, ZH, 106, True)
        text(150, 597, "Annual report and review", "年度報告與審閱紀錄", 60, False, "#495B70")
        draw.line((150, 805, 1650, 805), fill="#BAC6D1", width=4)
        text(150, 953, "Document review", "文件審閱", 73, True)
        text(150, 1110, "Check the original before sharing.", "分享前請先檢查原始文件。")
        text(150, 1260, "The final copy is ready for review.", "這份資料可以搜尋和複製。")
        draw.rectangle((150, 1540, 1650, 1880), fill="#ECF2FC")
        text(218, 1600, "Reference number", "參考編號", 48, True, "#0649AF")
        text(218, 1702, "AC 2486", "AC 2486", 70, True)
        text(150, 2170, "Archive copy    /    01", "存檔副本    /    02", 44, False, "#495B70")
        pdf.drawImage(ImageReader(scan), 0, 0, 600, 800)
        pdf.showPage()
    pdf.setFont("Helvetica", 24)
    pdf.drawString(50, 704, "Existing digital text")
    pdf.showPage()
    pdf.showPage()
    pdf.save()


def make_orders(root):
    """JPEG scans with small type, decimal amounts, and a slight tilt."""
    pdf = Canvas(str(root / "Orders.pdf"), pagesize=(595, 842), invariant=1)
    rows = [
        (60, 26, EN, ZH),
        (121, 16, "Purchase order", "採購明細表"),
        (172, 12, "Reference AC 2486", "參考編號 AC 2486"),
        (201, 11, "Delivery date  14 October 2026", "交貨日期   2026 年 10 月 14 日"),
        (286, 12, "Description                         Quantity        Total", "品名                                   數量             金額"),
        (332, 11, "Packing paper                        24             32.50", "包裝用紙                               24              32.50"),
        (365, 11, "Document sleeves                  48             98.00", "透明文件夾                           48              98.00"),
        (398, 11, "Archive folders                       12             54.00", "檔案夾                                   12              54.00"),
        (451, 12, "Total amount due                                   184.50", "應付總額                                               184.50"),
        (549, 10, "Please review the invoice before payment.", "付款前請先核對發票明細。"),
        (577, 10, "File a copy with the original purchase order.", "請將副本和原始訂單一併存檔。"),
    ]
    for zh, dpi in ((False, 145), (True, 190)):
        scale = dpi / 72
        scan = Image.new("RGB", (int(595 * scale), int(842 * scale)), (247, 246, 239))
        draw = ImageDraw.Draw(scan)
        faces = ("msjh.ttc", "msjhbd.ttc") if zh else ("segoeui.ttf", "segoeuib.ttf")
        for i, (top, size, en, ch) in enumerate(rows):
            face = faces[i in (0, 1, 4, 8)]
            font = ImageFont.truetype(str(Path(os.environ["WINDIR"]) / "Fonts" / face), int(scale * size))
            draw.text((int(62 * scale), int(top * scale)), ch if zh else en,
                      font=font, fill=(35, 55, 86) if i < 2 else (53, 51, 58))
        for y in (263, 316, 431, 506):
            draw.line((int(60 * scale), int(y * scale), int(500 * scale), int(y * scale)),
                      fill=(136, 147, 166), width=2)
        path = root / f"sheet{int(zh)}.jpg"
        scan.save(path, quality=47, subsampling=2)
        pdf.saveState()
        pdf.translate(595 / 2, 842 / 2)
        pdf.rotate(ORDER_TILT[zh])
        pdf.drawImage(str(path), -595 / 2, -842 / 2, 595, 842)
        pdf.restoreState()
        pdf.showPage()
    pdf.save()


def make_skew(root):
    pdf = PdfWriter()
    for angle, source in zip(SKEW, PdfReader(root / "Archive.pdf").pages[:2], strict=True):
        page = pdf.add_page(source)
        page.add_transformation(
            Transformation().translate(-300, -400).rotate(angle).translate(300, 400)
        )
    pdf.write(root / "Skew.pdf")


def make_cases(root):
    make_archive(root)
    make_orders(root)
    make_skew(root)
    cases = {"Archive": [EN, ZH, "Existing digital text", ""], "Orders": [EN, ZH], "Skew": [EN, ZH]}
    for index, language in enumerate(("En", "Zh")):
        for kind in ("Angles", "Baked"):
            path = kind + language
            pdf = PdfWriter()
            for turn in ANGLES:
                page = pdf.add_page(PdfReader(root / "Archive.pdf").pages[index])
                page.rotate(turn)
                if kind == "Baked":
                    page.transfer_rotation_to_content()
            pdf.write(root / f"{path}.pdf")
            cases[path] = [ZH if index else EN] * 4
    for name in ("CutScans", "BigScan", "SmallScan"):
        pdf = PdfWriter()
        for source in PdfReader(root / "Archive.pdf").pages[:2]:
            page = pdf.add_page(source)
            if name == "CutScans":
                page.cropbox = RectangleObject((15, 15, 590, 785))
            else:
                page.scale_by(1.8 if name == "BigScan" else 0.5)
        pdf.write(root / f"{name}.pdf")
        cases[name] = [EN, ZH]
    return cases


def render(path, page, size=1080):
    output = subprocess.run(
        ["pdftoppm", "-cropbox", "-scale-to", str(size), "-f", str(page),
         "-singlefile", "-png", str(path)], check=True, stdout=subprocess.PIPE
    )
    with Image.open(BytesIO(output.stdout)) as image:
        return image.convert("RGB")


def verify(root, cases):
    for name, headings in cases.items():
        path = root / f"{name}.pdf"
        saved = root / ("ocr-saved.pdf" if name == "Archive" else f"{name}-saved.pdf")
        before, after = PdfReader(path), PdfReader(saved)
        for idx, (a, b, phrase) in enumerate(zip(before.pages, after.pages, headings, strict=True), 1):
            where = f"{name} page {idx}"
            if (a.rotation, a.cropbox, a.mediabox) != (b.rotation, b.cropbox, b.mediabox):
                raise AssertionError(f"{where} changed geometry")
            value = b.extract_text().strip()
            if phrase in (EN, ZH):
                if a.extract_text().strip() or phrase not in value or "2486" not in value:
                    raise AssertionError(f"{where} missing OCR phrase or number: {value!r}")
            elif value != phrase:
                raise AssertionError(f"{where} changed existing text: {value!r}")
            if name == "Orders":
                phrases = (["付款前請先核對發票明細", "包裝用紙"] if phrase == ZH
                           else ["Please review the invoice", "Packing paper"])
                for token in [*phrases, "32.50", "98.00", "54.00", "184.50"]:
                    if token not in value:
                        raise AssertionError(f"{where} missing small print {token!r}: {value!r}")
            old, new = render(path, idx), render(saved, idx)
            if old.size != new.size or ImageChops.difference(old, new).getbbox() is not None:
                raise AssertionError(f"{where} changed visible pixels")
            # Comparing two blank renders can hide a missing font on a digital page.
            visible = ImageChops.invert(new).getbbox()
            if bool(phrase) != bool(visible):
                raise AssertionError(f"{where} unexpected visible content bounds {visible}")
            if phrase == "Existing digital text":
                left, top, right, bottom = visible
                if not (left < new.width * .1 and right > new.width * .38
                        and .08 < top / new.height < bottom / new.height < .16):
                    raise AssertionError(f"{where} digital text outside expected bounds {visible}")
        print(f"{name} passed ({len(headings)} {'page' if len(headings) == 1 else 'pages'})", flush=True)
    print(f"Verified {sum(map(len, cases.values()))} pages with pypdf and Poppler.")


def verify_underlines(root, cases):
    """Read fresh markup in an independent viewer, including rotated images."""
    count = 0
    for name, headings in cases.items():
        if name == "Archive":  # exercised separately for mixed, blank and digital pages
            continue
        saved = root / f"{name}-saved.pdf"
        marked = root / f"{name}-underlined.pdf"
        original, annotated = PdfReader(saved), PdfReader(marked)
        for index, (a, b, title) in enumerate(zip(original.pages, annotated.pages, headings, strict=True)):
            where = f"{name} page {index + 1}"
            if (a.extract_text() != b.extract_text() or title not in b.extract_text()
                    or (a.cropbox, a.mediabox, a.rotation) != (b.cropbox, b.mediabox, b.rotation)):
                raise AssertionError(f"{where} changed text or page boxes")
            marks = [item.get_object() for item in b["/Annots"]]
            if len(marks) != 1 or marks[0]["/Subtype"] != "/Underline" or "/AP" not in marks[0]:
                raise AssertionError(f"{where} expected a single visible underline")

            # The fixture turns pages clockwise, either in /Rotate or in the image.
            angle = ANGLES[index] if name.startswith(("Angles", "Baked")) else 0
            before, after = (render(path, index + 1, 2400).rotate(angle, expand=True)
                             for path in (saved, marked))
            # Measure in the printed baseline's coordinates, independent of
            # the angle guessed by OCR. A matching underline is nearly flat.
            angles = {"Orders": ORDER_TILT, "Skew": SKEW}.get(name)
            skew = angles[index] if angles else 0.0
            stroke = ImageChops.difference(before, after).rotate(-skew).getbbox()
            before = before.rotate(-skew, fillcolor="white")
            width, height = before.size
            # Only the heading lies within this vertical band in each test scan.
            start, end = (0.05, 0.14) if name == "Orders" else (0.14, 0.245)
            top = round(height * start)
            title_area = before.crop((0, top, width, round(height * end)))
            printed = title_area.convert("L").point(lambda value: 255 if value < 160 else 0).getbbox()
            if not stroke or not printed:
                raise AssertionError(f"{where} missing underline or printed heading")
            gap = stroke[1] - top - printed[3]
            if (not 0 <= gap <= height * 0.012 or stroke[3] - stroke[1] > height * 0.01
                    or max(abs(stroke[i] - printed[i]) for i in (0, 2)) > width * 0.01):
                raise AssertionError(f"{where} printed={printed} top={top} underline={stroke} gap={gap}")
            count += 1
    print(f"Verified {count} saved underlines against the original scanned headings.")


def verify_portable(root, executable, screenshots=False):
    """Run the actual application through AccessKit without moving the system pointer."""
    if not shutil.which("pwsh"):
        raise SystemExit("The optional desktop check needs PowerShell 7 (pwsh).")
    make_archive(root)
    source = PdfReader(root / "Archive.pdf")
    cases = {"English": [EN], "TraditionalChinese": [ZH]}
    for idx, language in enumerate(cases):
        document = PdfWriter()
        document.add_page(source.pages[idx])
        document.write(root / f"{language}.pdf")
    shutil.copyfile(root / "Archive.pdf", root / "Mixed.pdf")
    cases["Mixed"] = [EN, ZH, "Existing digital text", ""]
    make_orders(root)
    cases["Orders"] = [EN, ZH]
    make_skew(root)
    cases["Skew"] = [EN, ZH]
    for language in cases:
        subprocess.run(
            ["pwsh", "-NoProfile", "-File", str(REPO / "scripts" / "verify_packaged_ocr.ps1"),
             "-Executable", str(executable.resolve(strict=True)), "-TestFolder", str(root),
             "-Language", language, *(["-Screenshots"] if screenshots else [])], check=True
        )
    verify(root, cases)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package", type=Path, metavar="RDF.exe",
                        help="Check a portable EXE on an interactive Windows desktop with PowerShell 7")
    parser.add_argument("--evidence", type=Path, metavar="DIR",
                        help="Keep synthetic PDFs and window captures in a new folder with --package")
    args = parser.parse_args()
    if args.evidence is not None and not args.package:
        parser.error("--evidence requires --package")
    if os.name != "nt" or not shutil.which("pdftoppm"):
        raise SystemExit("Run on Windows with pdftoppm on PATH.")
    dist = REPO / "dist"
    dist.mkdir(exist_ok=True)
    if args.evidence is not None:
        args.evidence.mkdir(parents=True, exist_ok=False)
        verify_portable(args.evidence.resolve(), args.package, screenshots=True)
        return
    with tempfile.TemporaryDirectory(dir=dist, prefix="windows-ocr-") as temp:
        root = Path(temp)
        if args.package:
            verify_portable(root, args.package)
            return
        cases = make_cases(root)
        env = os.environ.copy()
        env.setdefault("RDF_PDFIUM_DIR", str(REPO / ".rdf-runtime"))
        env.update(RDF_OCR_MATRIX=str(root), RDF_OCR_SAMPLE=str(root / "Archive.pdf"))
        subprocess.run(
            ["cargo", "test", "--locked", "--release", "--target",
             "x86_64-pc-windows-msvc", "edited_pdf_reopens_and_history_restores_content",
             "--", "--nocapture"], check=True, cwd=REPO, env=env
        )
        verify(root, cases)
        verify_underlines(root, cases)


if __name__ == "__main__":
    main()
