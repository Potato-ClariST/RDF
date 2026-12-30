"""Check RDF_VERIFY_PICTURES_DIR synthetic PDFs with pypdf and Poppler.

Run with python scripts/verify_picture_edits.py <fixture directory>.
Reads only the generated cases. No images or PDFs are written.
"""

import argparse
import io
import subprocess
from pathlib import Path

from PIL import Image, ImageChops, ImageFilter
from pypdf import PdfReader


def render(path, page=1):
    process = subprocess.run(
        ["pdftoppm", "-singlefile", "-cropbox", "-r", "144", "-png",
         "-f", str(page), "-l", str(page), str(path)],
        capture_output=True, check=True, timeout=30,
    )
    return Image.open(io.BytesIO(process.stdout)).convert("RGB")


def draws(pdf):
    page = pdf.pages[0]
    resources = page["/Resources"]["/XObject"]
    images = [
        resources[operands[0]]
        for operands, operator in page.get_contents().operations
        if operator == b"Do"
    ]
    assert len(images) == 2
    return images


def image_data(image):
    alpha = image["/SMask"].get_data() if "/SMask" in image else None
    return image["/Width"], image["/Height"], image.get_data(), alpha


def pixels(image):
    width, height, rgb, mask = image_data(image)
    source = Image.frombytes("RGB", (width, height), rgb)
    source.putalpha(255 if mask is None else Image.frombytes("L", (width, height), mask))
    return source


def check_crop(source, edited, style, turn):
    # Compute the right-half crop independently from the original XObject.
    # Compare every channel, including RGB under fully transparent pixels.
    raw = pixels(source)
    if style == "mirror":
        raw = raw.transpose(Image.Transpose.FLIP_LEFT_RIGHT)
    if style == "turned":
        raw = raw.transpose(Image.Transpose.ROTATE_270)
    rotated = raw.rotate(-turn, expand=True)
    right = rotated.crop((rotated.width // 2, 0, rotated.width, rotated.height))
    expected = right.rotate(turn, expand=True)
    actual = pixels(edited)
    assert actual.size == expected.size
    assert actual.tobytes() == expected.tobytes()


def projection(turn, x, y):
    # The synthetic CropBox is [10, 10, 390, 290], with y increasing up.
    left, top = x - 10, 290 - y
    rotated = {
        0: (left, top),
        90: (280 - top, left),
        180: (380 - left, 280 - top),
        270: (top, 380 - left),
    }[turn]
    return tuple(2 * coordinate for coordinate in rotated)


def check(directory, style, turn):
    paths = [directory / f"{step}-{style}-{turn}.pdf"
             for step in ("Input", "Cropped", "Replaced")]
    documents = [PdfReader(str(path), strict=True) for path in paths]
    original, cropped, replaced = documents
    shared = image_data(draws(original)[1])
    assert image_data(draws(original)[0]) == shared
    for pdf in documents:
        assert len(pdf.pages) == 2
        assert image_data(draws(pdf)[1]) == shared
        for page in pdf.pages:
            assert page.rotation == turn
            assert list(page.cropbox) == [10, 10, 390, 290]
            assert "Keep this text" in page.extract_text()
    check_crop(draws(original)[0], draws(cropped)[0], style, turn)
    width, height, _, mask = image_data(draws(replaced)[0])
    assert (width, height) == (96, 96)
    assert mask.count(255) == 72 * 72 and mask.count(0) == 96 * 96 - 72 * 72

    before, cut, new = [render(path) for path in paths]
    second = render(paths[0], 2)
    for path in paths[1:]:
        assert ImageChops.difference(second, render(path, 2)).getbbox() is None
    endpoints = [(40, 70), (120, 190)] if style == "turned" else [(40, 90), (160, 170)]
    horizontal, vertical = zip(*(projection(turn, x, y) for x, y in endpoints))
    left, right = sorted(horizontal)
    top, bottom = sorted(vertical)
    middle = (left + right) // 2
    for image in (cut, new):
        changed = ImageChops.difference(before, image).getbbox()
        assert changed is not None
        assert changed[0] >= left - 2 and changed[2] <= right + 2, changed
        assert changed[1] >= top - 2 and changed[3] <= bottom + 2, changed
        assert image.getpixel(projection(turn, 115, 120)) == (0, 0, 0)
    # Ignore two pixels at the boundary to allow renderer antialiasing.
    retained = (middle + 2, top + 2, right - 2, bottom - 2)
    # Poppler filters a soft mask differently when its extent changes. The
    # object pixels above must match exactly. A displayed edge pixel must
    # remain within the original 3x3 neighbourhood's RGB range.
    reference = before.crop(retained)
    actual = cut.crop(retained)
    lower = reference.filter(ImageFilter.MinFilter(3))
    upper = reference.filter(ImageFilter.MaxFilter(3))
    for excess in (ImageChops.subtract(actual, upper), ImageChops.subtract(lower, actual)):
        assert max(high for _, high in excess.getextrema()) <= 4, excess.getextrema()
    colours = new.crop(retained).getcolors(100000)
    assert colours and any(rgb == (245, 175, 5) for _, rgb in colours)
    print(f"{style} {turn:3} degrees passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    for turn in (0, 90, 180, 270):
        check(args.directory, "plain", turn)
    check(args.directory, "mirror", 0)
    check(args.directory, "turned", 90)


if __name__ == "__main__":
    main()
