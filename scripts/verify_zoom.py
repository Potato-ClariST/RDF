"""Check Windows percentage zoom with the blue bar on schedule.pdf."""

import argparse
from pathlib import Path

from PIL import Image, ImageChops


def read(path):
    with Image.open(path) as image:
        return image.convert("RGB")


def mark(image, dpi, sidebar):
    # The first mark on each page is a 28 × 5 pt blue rectangle,
    # 65 pt from the left edge and 56 pt below the top of the sheet.
    red, _, blue = image.split()
    ink = ImageChops.subtract(blue, red).point(lambda v: 255 if v > 105 else 0)
    left = round((sidebar + 6) * dpi)
    top = round(174 * dpi)
    mask = ink.crop((left, top, image.width - round(20 * dpi), image.height - round(55 * dpi)))
    _, rows = mask.getprojection()
    y = rows.index(1)
    end = rows.index(0, y)
    x, _, last, _ = mask.crop((0, y, mask.width, end)).getbbox()
    return tuple(v / dpi for v in (left + x, top + y, last - x, end - y))


def check(directory, name, resume, compact):
    width, height = (720, 560) if compact else (1280, 850)

    def shot(stage):
        return read(directory / f"{name}-{stage}.png")

    first = shot("first")
    dpi = first.width / width
    assert abs(first.height / dpi - height) <= 1, (name, first.size, "window size")
    ratios = {
        "preset": 1.25,
        "plus": 1.5625,
        "minus": 1.25,
        "custom": 1.375,
        "corrected": 1,
        "tab": 1.25,
        "next": 1.25,
        "wide": 1.25,
        "restored": 1.25,
    }
    for stage, zoom in ratios.items():
        sidebar = 0 if stage == "wide" else 149
        x, y, w, h = mark(shot(stage), dpi, sidebar)
        scale = zoom * 96 / 72
        assert abs(w - 28 * scale) < 2.5 and abs(h - 5 * scale) < 2.5, (name, stage, "scale", w, h)
        assert abs(y - 181 - 56 * scale) < 4, (name, stage, "top", y)
        left = sidebar + max(20, (width - sidebar - 612 * scale) / 2)
        assert abs(x - left - 65 * scale) < 4, (name, stage, "left", x)

    def same(a, b, stage):
        assert a.size == b.size
        region = tuple(round(i * dpi) for i in (180, 231, width - 30, height - 80))
        diff = ImageChops.difference(a.crop(region), b.crop(region)).getbbox()
        assert not diff, (name, stage, diff)

    same(first, shot("page"), "fit page")
    same(shot("preset"), shot("minus"), "step down")
    same(shot("preset"), shot("tab"), "Tab")
    same(shot("custom"), shot("cancel"), "Escape")
    same(shot("custom"), shot("invalid"), "invalid input")
    same(shot("next"), shot("restored"), "sidebar")
    same(shot("next"), read(directory / f"{resume}-resumed.png"), "reopen")
    original = Path(__file__).resolve().parents[1] / "tests/fixtures/schedule.pdf"
    assert (directory / f"{name}.pdf").read_bytes() == original.read_bytes()
    print(name, "alignment, magnification, document and restart checks passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("prefix")
    args = parser.parse_args()
    check(args.directory, args.prefix + "Read", args.prefix + "Resume", False)
    check(args.directory, args.prefix + "Short", args.prefix + "Return", True)
