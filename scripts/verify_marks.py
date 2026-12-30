"""Independently check RDF's synthetic Fill & Sign PDFs with pypdf, Pillow and Poppler."""

import argparse
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import subprocess

from PIL import Image, ImageChops
from pypdf import PdfReader


def require(condition, message):
    if not condition:
        raise ValueError(message)


def render(file, index=0):
    result = subprocess.run(
        ["pdftoppm", "-f", str(index + 1), "-singlefile", "-cropbox", "-r", "144",
         "-png", str(file.resolve())], check=True, stdout=subprocess.PIPE,
    )
    return Image.open(BytesIO(result.stdout)).convert("RGB")


def read_marks(page):
    """Only accept image draws in RDF's own marked content, ignoring ordinary images."""
    commands = page.get_contents()
    stack = []
    records = []
    matrix = None
    for args, op in commands.operations if commands is not None else []:
        if op in (b"BMC", b"BDC"):
            stack.append(args[0])
            matrix = None
        elif op == b"EMC":
            stack.pop()
        elif op == b"cm":
            matrix = tuple(map(float, args))
        elif op == b"Do" and "/RDFFillAndSign" in stack:
            item = page["/Resources"]["/XObject"][args[0]]
            require(item["/Subtype"] == "/Image", "Expected placed image")
            mask = item["/SMask"]
            alpha = mask.get_data()
            require(mask["/Width"] == item["/Width"] and mask["/Height"] == item["/Height"],
                    "Mask dimensions changed")
            require(min(alpha) == 0 and max(alpha) >= 200, "Missing transparent or opaque pixels")
            require(matrix is not None and matrix[1:3] == (0, 0), "Missing mark transform")
            require(matrix[0] > 0 and matrix[3] > 0, "Collapsed mark")
            records.append((matrix, sha256(item.get_data() + alpha).digest()))
    require(not stack, "Unclosed marked content")
    return records


def compare(before, after, index=0):
    a, b = render(before, index), render(after, index)
    require(a.size == b.size, f"Paper dimensions changed in {after}")
    return ImageChops.difference(a, b)


def check_scan(before, after):
    docs = [PdfReader(path) for path in (before, after)]
    for doc in docs:
        require(len(doc.pages) == 1, "Expected one OCR page")
        page = doc.pages[0]
        require(page.extract_text().strip() == "Example", "Hidden text changed")
        ops = page.get_contents().operations
        require(sum(args == ["/I"] and op == b"Do" for args, op in ops) == 2,
                "OCR or background image lost")
        require(any(args == ["/Artifact"] and op == b"BMC" for args, op in ops),
                "Missing original artifact")

    def image(doc):
        return doc.pages[0]["/Resources"]["/XObject"]["/I"].get_data()

    require(image(docs[0]) == image(docs[1]), "Source scan changed")
    marks = read_marks(docs[1].pages[0])
    require(len(marks) == 1, "Expected only the new mark on OCR page")
    (w, _, _, h, x, y), _ = marks[0]
    difference = compare(before, after)
    box = difference.getbbox()
    require(box is not None and box[0] >= 2*x-2 and box[1] >= 2*(600-y-h)-2
            and box[2] <= 2*(x+w)+2 and box[3] <= 2*(600-y)+2,
            f"Rendered change outside the new mark in {after.name}")
    return marks[0]


def verify_fixture(folder):
    paper, result = folder / "Mark-paper.pdf", folder / "Mark-result.pdf"
    doc = PdfReader(result)
    require(len(doc.pages) == 4, "Expected four rotations")
    require(not doc.get_fields(), "An appearance should not create a signature field")
    for i, page in enumerate(doc.pages):
        require(page.rotation == i * 90 and list(page.cropbox) == [16, 16, 416, 616],
                "Rotation or cropping changed")
        require(len(read_marks(page)) == 8, f"Expected eight marks on page {i+1}")
        diff = compare(paper, result, i)
        width, height = diff.size
        require((width, height) == ((1200, 800) if i % 2 else (800, 1200)), "Wrong orientation")
        # Coordinates in the visible, rotated page. Each area must change only in its own bounds.
        expected = [(.72, .71, 52, 52), (.35, .2, 133, 54), (.75, .2, 58, 24)]
        expected += [(.14 + n * .18, .41, 29, 29) for n in range(5)]
        require(diff.getpixel((round(.72*width), round(.71*height))) == (0, 0, 0),
                "Circle lost its transparent centre")
        for x, y, w, h in expected:
            cx, cy = round(x*width), round(y*height)
            region = (cx-w-3, cy-h-3, cx+w+3, cy+h+3)
            require(diff.crop(region).getbbox() is not None, f"Missing artwork on page {i+1}")
            diff.paste((0, 0, 0), region)
        require(diff.getbbox() is None, f"Changed paper outside the artwork on page {i+1}")
    check_scan(folder / "Mark-OCR-input.pdf", folder / "Mark-OCR-result.pdf")
    print("PASS 32 transparent images on four rotations and the OCR /Artifact control")


def verify_ui(folder):
    def path(name):
        return folder / (name + ".pdf")

    def marks(name, widths):
        pdf = PdfReader(path(name))
        require(len(pdf.pages) == 4, f"Unexpected page count in {name}")
        records = read_marks(pdf.pages[0])
        require(len(records) == len(widths), f"Wrong number of images in {name}")
        for (matrix, _), width in zip(records, widths):
            require(abs(matrix[0] - width) < 0.2, f"Incorrect width in {name}")
        for page in list(pdf.pages)[1:]:
            require(not read_marks(page), f"Unexpected mark on another page in {name}")
        return records

    base = "MadeOnce19"
    (placement, signature), = marks(base, [125])
    for name in ("Remembered19", "RememberedTwice19", "MarkRestored19"):
        require(marks(name, [125]) == [(placement, signature)], f"Changed artwork in {name}")
        require(compare(path(base), path(name)).getbbox() is None, f"Changed pixels in {name}")
    for index in range(4):
        require(compare(path("Mark-paper"), path("MarkRemoved19"), index).getbbox() is None,
                "Removing the mark did not restore the paper")
    marks("MarkRemoved19", [])
    (moved, picture), = marks("SignatureMoved19", [125])
    require(picture == signature and abs(moved[4] - placement[4] - 70.36) < 0.1
            and abs(moved[5] - placement[5] + 81.42) < 0.1, "Unexpected move")
    (resized, picture), = marks("SignatureSized19", [186.6])
    require(picture == signature and abs(resized[0]/resized[3] - placement[0]/placement[3]) < 0.01,
            "Resizing distorted the mark")
    marks("InitialPlaced19", [54])
    check = marks("CheckPlaced19", [17])[0][1]
    symbols = marks("AllSymbols19", [17, 17, 22, 9, 30])
    require(symbols[0][1] == check and len({s[1] for s in symbols}) == 5,
            "Expected five different symbols starting with a check mark")
    for name, width in [("MarkOcrPlaced19", 125), ("MarkOcrResized19", 186.6)]:
        m, raster = check_scan(path("Mark-OCR-input"), path(name))
        require(raster == signature and abs(m[0] - width) < 0.2, f"Changed OCR mark in {name}")
    contacts = {"WroteForm19": "Test Reader", "FieldPhone19": "555-0109",
                "FieldMail19": "a@example.org", "FieldStreet19": "8 Test Road"}
    before = PdfReader(path("AutoForm")).get_fields()
    for name, value in contacts.items():
        pdf = PdfReader(path(name))
        require(pdf.get_form_text_fields() == {"Full name": value}, f"Missing value in {name}")
        fields = pdf.get_fields()
        require(before.keys() == fields.keys() and
                all(v.get("/V") == fields[k].get("/V") for k, v in before.items() if k != "Full name"),
                f"Changed a different field in {name}")
        require(compare(path("AutoForm"), path(name)).getbbox() is not None,
                f"Missing field appearance in {name}")
    print("PASS placement, reuse, removal, undo, resize, symbols, OCR and four field values")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="Test output from RDF_VERIFY_MARKS_DIR")
    parser.add_argument("--ui", type=Path, help="Optional folder with synthetic Windows UI outputs")
    args = parser.parse_args()
    verify_fixture(args.folder)
    if args.ui:
        verify_ui(args.ui)
