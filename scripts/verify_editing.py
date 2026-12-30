"""Read and render the synthetic editing PDFs written by the Rust integration test.

Set RDF_VERIFY_EDIT to an empty folder before running the PDF test. Run this
script with that folder. Requires pypdf, Pillow and pdftoppm on PATH.
"""

import argparse
from io import BytesIO
from pathlib import Path
import subprocess

from PIL import Image, ImageChops
from pypdf import PdfReader, PdfWriter
from tempfile import TemporaryDirectory


def render(path, number=2):
    process = subprocess.run(
        ["pdftoppm", "-f", str(number), "-l", str(number), "-r", "120",
         "-singlefile", "-png", path],
        check=True, capture_output=True,
    )
    errors = process.stderr.decode(errors="replace").splitlines()
    for line in errors:
        if "No display font for" not in line:
            print(line)
    return Image.open(BytesIO(process.stdout)).convert("RGB")


def check_paragraphs(folder, chinese):
    source = folder / "Harbour.pdf"
    original = PdfReader(source)
    original_image = render(source)
    expected = {
        "Reflow": ("The team mapped the shoreline before sunrise. We will compare the "
                   "new readings with the spring survey. Next visit on Thursday."),
        "Local": ("小組清晨到達碼頭，並記錄海岸線的變化。下一次測量將於星期四進行。請帶備最新的海圖。"
                  if chinese else "Initial draft. Second line."),
        "Reedited": ("Please check the latest map before the team meets at the pier. "
                     "Next visit on Thursday."),
    }
    for name, phrase in expected.items():
        for turn in range(1 if name == "Reedited" else 4):
            stem = name if name == "Reedited" else f"{name}-{turn}"
            path = folder / (stem + ".pdf")
            result = PdfReader(path)
            assert len(result.pages) == len(original.pages) == 4
            for index in (0, 2, 3):
                assert result.pages[index].extract_text() == original.pages[index].extract_text()
            page = result.pages[1]
            assert page.rotation == 90 * turn
            contents = "".join(page.extract_text().split())
            assert contents == "".join((
                "RDF / FIELD NOTES 01 Harbour survey " + phrase +
                " EAST PIER Next review The final chart will be available on Friday."
            ).split()), (stem, contents)
            image = render(path)
            assert image.size == original_image.rotate(-90 * turn, expand=True).size
            if turn == 0:
                x, y, right, bottom = ImageChops.difference(image, original_image).getbbox()
                assert 0.105 * image.width < x < right < 0.68 * image.width
                assert 0.22 * image.height < y < bottom < 0.58 * image.height
            image.save(folder / (stem + "-check.png"))
            print(f"{stem} passed")


def check_alignment(folder, chinese):
    """Measure actual ink in Poppler, independently of PDFium's bounds."""
    original = PdfReader(folder / "Harbour.pdf")
    for turn in range(4):
        # Compare with an unedited page rendered at the same rotation so
        # pixel rounding on the non-integer A4 sheet cancels out.
        original_page = PdfReader(folder / "Harbour.pdf").pages[1]
        writer = PdfWriter()
        writer.add_page(original_page.rotate(90 * turn))
        with TemporaryDirectory(dir=folder) as tmp:
            ref = Path(tmp) / "reference.pdf"
            writer.write(ref)
            reference = render(ref, 1).rotate(90 * turn, expand=True)

        for mode in ("Center", "Right"):
            for local in ("false", "true"):
                stem = f"{mode}-{local}-{turn}"
                path = folder / (stem + ".pdf")
                result = PdfReader(path)
                assert len(result.pages) == len(original.pages) == 4
                assert result.pages[1].rotation == turn * 90
                for i in (0, 2, 3):
                    assert original.pages[i].extract_text() == result.pages[i].extract_text()
                expected = ("晨早潮汐記錄。小組" if chinese and local == "true"
                            else "The morning tide. Short note")
                expected = ("RDF / FIELD NOTES 01 Harbour survey " + expected
                            + " The next checkpoint. EAST PIER Next review "
                              "The final chart will be available on Friday.")
                actual = result.pages[1].extract_text()
                assert "".join(actual.split()) == "".join(expected.split()), (stem, actual)
                image = render(path).rotate(90 * turn, expand=True)
                assert image.size == reference.size
                x1, y1, x2, y2 = ImageChops.difference(reference, image).getbbox()
                assert 0.10 * image.width <= x1 < x2 < 0.55 * image.width, (stem, x1, x2)
                assert 0.24 * image.height <= y1 < y2 < 0.33 * image.height, (stem, y1, y2)
                scale = 120 / 72
                anchors = []
                for row in range(3):
                    baseline = 0.265 * image.height + 14 * 1.45 * row * scale
                    box = (0, round(baseline - 15 * scale), round(0.6 * image.width),
                           round(baseline + 4 * scale))
                    ink = image.crop(box).convert("L").point(lambda x: 255 if x < 200 else 0)
                    left, _, right, _ = ink.getbbox()
                    anchor = (left + right) / 2 if mode == "Center" else right
                    anchors.append(anchor / scale)
                target = 0.11 * image.width / scale + (116.5 if mode == "Center" else 233)
                error = max(abs(x - target) for x in anchors)
                assert error <= 1.25, (stem, anchors, target)
                assert max(anchors) - min(anchors) <= 1.25, (stem, anchors)
                image.save(folder / (stem + "-check.png"))
                print(f"{stem} alignment within {error:.2f} pt")


def check_forms(folder, chinese):
    def read(name, page=2):
        path = folder / (name + ".pdf")
        doc = PdfReader(path)
        image = render(path, page)
        image.save(folder / (name + "-check.png"))
        fields = doc.get_fields()
        widgets = [item.get_object() for item in doc.pages[page - 1]["/Annots"]
                   if item.get_object()["/Subtype"] == "/Widget"]
        print(f"{name} has {len(fields)} fields and {len(widgets)} widgets")
        return fields, widgets, image

    fields, widgets, blank = read("Designed")
    assert len(fields) == 8 and len(widgets) == 10
    assert all(w["/AS"] == "/Off" for w in widgets[6:])
    assert fields["Contact"]["/Ff"] & 2
    fields, widgets, filled = read("Completed")
    assert fields["Contact"]["/V"] == "Mira Chen"
    assert fields["Session"]["/V"] == "Afternoon"
    assert fields["Notes"]["/V"] == "Meet at the east pier."
    assert fields["Alternative"]["/V"] == "Noon"
    assert fields["Arrival"]["/V"] == "Morning"
    assert fields["Availability"]["/V"] == ["Morning", "Evening"]
    assert fields["Briefing"]["/V"] == "/Choice3"
    assert fields["Confirmed"]["/V"] == "/Yes"
    assert [w["/AS"] for w in widgets[6:]] == ["/Off", "/Off", "/Choice3", "/Yes"]
    difference = ImageChops.difference(blank, filled)
    for widget in widgets[:6] + widgets[8:]:
        left, bottom, right, top = widget["/Rect"]
        scale = 120 / 72
        box = (left * scale, blank.height - top * scale, right * scale,
               blank.height - bottom * scale)
        assert difference.crop(box).getbbox(), widget

    fields, widgets, _ = read("Revised")
    assert "Notes" not in fields and "Contact" not in fields
    assert fields["Visitor name"]["/V"] == "Mira Chen"
    assert not fields["Visitor name"]["/Ff"] & 2
    assert fields["Briefing"]["/V"] == "/Choice2"
    assert [w["/AS"] for w in widgets[5:]] == ["/Off", "/Choice2", "/Off", "/Off", "/Yes"]
    assert fields["Availability"]["/V"] == ["Morning", "Evening"]
    assert widgets[4]["/I"] == [1, 2]

    fields, widgets, _ = read("Multiline")
    assert fields["Contact"]["/V"] == ("林嘉欣" if chinese else "Lin")
    assert fields["Notes"]["/V"].splitlines() == (
        ["星期四上午十點，請大家準時到東碼頭集合，一齊出發。", "帶備地圖。"] if chinese else
        ["Please meet at the east pier on Thursday morning for the survey.", "Bring a map."]
    )
    for widget in (widgets[0], widgets[2]):
        ap = widget["/AP"]["/N"]
        left, bottom, right, top = widget["/Rect"]
        bbox = ap["/BBox"]
        assert abs(bbox[2] - right + left) < 0.01 and abs(bbox[3] - top + bottom) < 0.01
        if chinese:
            font = ap["/Resources"]["/Font"]["/F0"]
            assert font["/ToUnicode"].get_data()
            descendant = font["/DescendantFonts"][0].get_object()
            assert descendant["/FontDescriptor"]["/FontFile2"].get_data()

    fields, _, _ = read("Extended", 1)
    assert fields["Delivery method"]["/Opt"][0] == ["pickup", "Collect in person"]
    assert fields["Delivery method"]["/V"] == "pickup"
    for turn in range(4):
        fields, _, _ = read(f"RotatedForm-{turn}")
        assert fields["Approved"]["/V"] == "/Yes"
        assert fields.get("時間", fields.get("Time"))["/V"] == ("下午" if chinese else "Afternoon")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    if not __debug__:
        parser.error("Python assertions must be enabled")
    has_chinese = Path("C:/Windows/Fonts/msjh.ttc").is_file()
    check_paragraphs(args.folder, has_chinese)
    check_alignment(args.folder, has_chinese)
    check_forms(args.folder, has_chinese)
    print("Saved editing samples passed independent checks.")
