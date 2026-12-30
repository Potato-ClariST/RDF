"""Check existing RDF layout fixture and Microsoft Print to PDF outputs, read-only.

Usage: python scripts/verify_print_layouts.py Print-layout.pdf output_directory
Requires pypdf, NumPy, Pillow and Poppler's pdftoppm on PATH. The fixture and
output names are defined in src/pdf/print_verification.rs. No printer is used.
"""
import argparse
import io
import subprocess
from pathlib import Path

import numpy as np
from PIL import Image
from pypdf import PdfReader


# Each inner row gives the left-to-right, then top-to-bottom visual slots of a
# single printed side. Zero is a required blank, including the booklet padding.
LAYOUTS = {
    "single": [[1]],
    "multiple": [[1, 2, 3, 4], [5, 0, 0, 0]],
    "booklet": [[0, 1], [2, 0], [0, 3], [4, 5]],
    "poster": [[1]] * 4,
    "selection": [[2]],
}
POSTER_MM = np.array([400., 600.]) * 25.4 / 72 * 2  # 200% of cropped page 1
A4 = np.array([210., 297.])


def require(condition, message):
    if not condition:
        raise ValueError(message)


def render(path, number):
    process = subprocess.run(
        ["pdftoppm", "-f", str(number), "-l", str(number), "-singlefile",
         "-cropbox", "-r", "100", "-png", str(path.resolve())],
        capture_output=True, timeout=90,
    )
    require(process.returncode == 0, process.stderr.decode(errors="replace"))
    with Image.open(io.BytesIO(process.stdout)) as image:
        return np.asarray(image.convert("RGB"))


def read_source(path):
    pdf = PdfReader(path)
    require(len(pdf.pages) == 5, "Expected the five-page Print-layout.pdf fixture")
    refs = {}
    for n, page in enumerate(pdf.pages, 1):
        require(page.rotation == (n - 1) * 90 % 360, f"Wrong source rotation on page {n}")
        require(list(page.cropbox) == [16, 16, 416, 616], f"Wrong source crop on page {n}")
        image = render(path, n)
        # Portrait slots turn landscape pages clockwise to maximize the fit.
        refs[n] = np.rot90(image, -1) if image.shape[1] > image.shape[0] else image
    return refs


def paper_mm(page):
    size = np.array([float(page.cropbox.width), float(page.cropbox.height)])
    size *= float(page.user_unit) * 25.4 / 72
    return size[::-1] if page.rotation % 180 else size


def bounds(name, i, slot):
    """Return expected logical paper bounds in mm and the source crop as fractions."""
    crop = np.array([0., 0., 1., 1.])
    if name == "poster":
        tile = A4 - 20.
        start = np.array([i % 2, i // 2]) * (tile - 6.)
        end = np.minimum(start + tile, POSTER_MM)
        return np.r_[10., 10., end - start + 10.], np.r_[start / POSTER_MM, end / POSTER_MM]
    if name == "multiple":
        centre = 10. + np.array([slot % 2 + .5, slot // 2 + .5]) * (A4 - 20.) / 2
        height = 136.5  # 10 mm margin, 1 mm inset around each cell
    elif name == "booklet":
        centre = np.array([10. + (slot + .5) * 138.5, 105.])
        height = 190.
    else:
        centre = A4 / 2
        height = 277.
        if name == "selection":
            # Upper-left 30% of the rotated view, then clockwise into portrait.
            crop = np.array([.7, 0., 1., .3])
    half = np.array([height / 3, height / 2])
    return np.r_[centre - half, centre + half], crop


def samples(image, crop):
    # Sample inside pixel edges to tolerate a one-pixel antialias fringe.
    x0, y0, x1, y1 = crop
    x = np.linspace(x0, x1, 162)[1:-1] * image.shape[1]
    y = np.linspace(y0, y1, 242)[1:-1] * image.shape[0]
    return image[np.ix_(y.astype(int), x.astype(int))].astype(np.int16)


def compare(actual, ref, crop, label):
    expected = samples(ref, crop)
    observed = samples(actual, (0., 0., 1., 1.))
    mismatch = np.mean(np.max(np.abs(observed - expected), axis=2) > 75)
    require(mismatch < .035, f"{label} wrong rotation or crop ({mismatch:.1%} mismatch)")
    # Digits distinguish 1, 4 and 5 and also 2 and 3, all sharing corner colors.
    a, b = (image.max(axis=2) < 110 for image in (observed, expected))
    if b.sum() > 80:
        overlap = (a & b).sum() / (a | b).sum()
        require(overlap > .65, f"{label} wrong page or orientation (digit overlap {overlap:.1%})")


def check_side(name, i, image, physical, refs):
    logical = A4[::-1] if name == "booklet" else A4
    if (physical[0] > physical[1]) != (logical[0] > logical[1]):
        image = np.rot90(image)
        physical = physical[::-1]
    scale = 1. if name == "poster" else min(physical / logical)
    translation = (physical - logical * scale) / 2
    pixels = np.array(image.shape[1::-1])
    mm_per_pixel = physical / pixels
    slots = LAYOUTS[name][i]
    columns = 2 if len(slots) > 1 else 1
    grid = np.array([columns, len(slots) // columns])
    measured = []
    for slot, page in enumerate(slots):
        label = f"{name} side {i+1} slot {slot+1} (page {page or 'blank'})"
        cell = np.array([slot % columns, slot // columns])
        x, y = pixels * cell // grid
        right, bottom = pixels * (cell + 1) // grid
        region = image[y:bottom, x:right]
        ink = region.min(axis=2) < 175
        if page == 0:
            require(not ink.any(), f"{label} unexpected marks")
            continue
        require(ink.any(), f"{label} missing")
        r, g, b = np.moveaxis(region, 2, 0)
        yellow = (r > 185) & (g > 185) & (b < 70)
        require(yellow.sum() < 8, f"{label} content leaked from outside CropBox")
        rows = np.flatnonzero(ink.any(axis=1))
        cols = np.flatnonzero(ink.any(axis=0))
        lo = np.array([x + cols[0], y + rows[0]])
        hi = np.array([x + cols[-1] + 1, y + rows[-1] + 1])
        require((lo > 0).all() and (hi < pixels).all(), f"{label} missing paper margin")
        actual = np.r_[lo, hi] * np.tile(mm_per_pixel, 2)
        expected, crop = bounds(name, i, slot)
        expected = expected * scale + np.tile(translation, 2)
        require(np.max(np.abs(actual - expected)) < 1.25,
                f"{label} scale or margins wrong, measured {actual.round(2)} mm, "
                f"expected {expected.round(2)} mm")
        compare(image[lo[1]:hi[1], lo[0]:hi[0]], refs[page], crop, label)
        measured.append((hi - lo) * mm_per_pixel)
    return measured


def check_poster(sizes):
    widths, heights = np.asarray(sizes).T
    overlap = np.r_[widths.reshape(2, 2).sum(axis=1) - POSTER_MM[0],
                    heights.reshape(2, 2).sum(axis=0) - POSTER_MM[1]]
    require(np.max(np.abs(overlap - 6.)) < 1., f"Wrong poster overlaps {overlap.round(2)} mm")
    return overlap


def verify(source, output):
    refs = read_source(source)
    for name, sides in LAYOUTS.items():
        path = output / f"{name}.pdf"
        pdf = PdfReader(path)
        require(len(pdf.pages) == len(sides), f"{path.name} expected {len(sides)} sides")
        measured = []
        for i, page in enumerate(pdf.pages):
            measured.extend(check_side(name, i, render(path, i+1), paper_mm(page), refs))
        detail = f", overlaps {check_poster(measured).round(2)} mm" if name == "poster" else ""
        print(f"PASS {path.name} ({len(sides)} sides{detail})")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture_pdf", type=Path)
    parser.add_argument("output_directory", type=Path)
    args = parser.parse_args()
    try:
        verify(args.fixture_pdf, args.output_directory)
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        raise SystemExit(f"FAIL {error}") from error
