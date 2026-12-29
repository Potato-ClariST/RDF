"""Independently check the Windows reading, recovery and font test PDFs.

Requires pypdf with AES support, Pillow and pdftoppm. The folder contains
Reading.pdf from RDF_VERIFY_READING and output from verify_packaged_find.ps1.
"""
import argparse
import os
from pathlib import Path
import struct

from PIL import Image, ImageChops, ImageDraw
from pypdf import PdfReader

from verify_editing import render


GREEN = (70, 222, 129)
SCHEDULE = Path(__file__).resolve().parents[1] / "tests/fixtures/schedule.pdf"
SELECTION = ("Start at the old stone pier and follow the path.\n"
             "COASTAL FIELD NOTES / 02\nAlong the breakwater")


def links(page):
    """Compare page targets, destination parameters, flags and exact URI."""
    result = []
    for ref in page.get("/Annots", []):
        ann = ref.get_object()
        if ann["/Subtype"] != "/Link":
            continue
        action = ann.get("/A", {})
        dest = ann.get("/Dest", action.get("/D"))
        target = (dest[0].get_object()["/Contents"].get_data(), *dest[1:]) if dest else ()
        result.append((ann["/Rect"], ann.get("/F"), action.get("/S"), action.get("/URI"), target))
    return result


def check_marks(source, result, kind, color, *, recovered=False, renders=None):
    before, after = PdfReader(source), PdfReader(result)
    assert len(before.pages) == len(after.pages) == 3
    geometry = []
    for index, (old, new) in enumerate(zip(before.pages, after.pages), 1):
        assert old.extract_text() == new.extract_text()
        assert old.mediabox == new.mediabox and old.rotation == new.rotation
        assert links(old) == links(new)
        marks = [a.get_object() for a in new.get("/Annots", [])
                 if a.get_object()["/Subtype"] != "/Link"]
        page = render(result, index)
        delta = ImageChops.difference(render(source, index), page)
        if renders:
            renders.mkdir(parents=True, exist_ok=True)
            page.save(renders / f"{result.stem}-{index}.png")
        if index > (1 if recovered else 2):
            assert not marks and not delta.getbbox(), (result, index)
            continue
        assert len(marks) == 1
        mark = marks[0]
        assert mark["/Subtype"] == "/" + kind
        assert tuple(round(v * 255) for v in mark["/C"]) == color
        points = list(map(float, mark["/QuadPoints"]))
        assert len(points) == (8 if index == 1 else 32), points
        geometry.append(points)
        if recovered:
            assert abs(points[0] - 65) < 2 and abs(points[2] - 129) < 2
            assert points[5] <= 465 <= points[1]
        else:
            assert len(links(new)) == (5 if index == 1 else 0)
            assert abs(points[0] - 56) < 2
            if index == 1:
                assert abs(points[2] - 418) < 2 and points[5] < 84 < points[1]
            else:
                assert abs(max(points[::2]) - 402) < 2
                assert min(points[1::2]) < 630 < max(points[1::2])
        # Poppler uses a slightly rounded end cap for highlights. Restrict
        # the allowed change to the actual marked lines plus that margin.
        assert delta.getbbox(), (result, index, "missing mark")
        for i in range(0, len(points), 8):
            xs, ys = points[i:i+8:2], points[i+1:i+8:2]
            pad = (max(ys) - min(ys)) * 0.35 + 2
            box = ((min(xs)-pad)*120/72, page.height-(max(ys)+pad)*120/72,
                   (max(xs)+pad)*120/72, page.height-(min(ys)-pad)*120/72)
            ImageDraw.Draw(delta).rectangle(box, fill=0)
        assert delta.getbbox() is None, (result, index, delta.getbbox())
    print(result.name, "text, links, marks and rendering passed for all three pages")
    return geometry


def tables(data):
    offset = struct.unpack_from(">I", data, 12)[0] if data[:4] == b"ttcf" else 0
    result = {}
    for i in range(struct.unpack_from(">H", data, offset + 4)[0]):
        tag, _, start, size = struct.unpack_from(">4sIII", data, offset + 12 + 16*i)
        result[tag] = data[start:start + size]
    return result


def check_font(path, protected=False):
    reader = PdfReader(path)
    assert reader.is_encrypted == protected
    if protected:
        assert not reader.decrypt("")
        assert reader.decrypt("sample only 15")
    page = reader.pages[0]
    assert "已核對 15" in page.extract_text()
    font = next(ref.get_object() for ref in page["/Resources"]["/Font"].values()
                if "MicrosoftJhengHei" in ref.get_object()["/BaseFont"])
    data = font["/DescendantFonts"][0].get_object()["/FontDescriptor"]["/FontFile2"].get_data()
    assert len(data) % 4 == 0
    assert sum(struct.unpack(f">{len(data)//4}I", data)) & 0xffffffff == 0xb1b0afba
    embedded = tables(data)
    source = tables((Path(os.environ["WINDIR"]) / "Fonts/msjh.ttc").read_bytes())
    for tag in (b"OS/2", b"name"):
        assert embedded[tag] == source[tag], tag
    assert struct.unpack_from(">H", embedded[b"OS/2"], 8)[0] in (0, 8)
    print(path.name, "text, protection, name table, embedding flags and checksum passed")


def check_frames(folder, prefix):
    """Compare the actual document area, excluding controls, themes and captions."""
    def area(stage):
        with Image.open(folder / f"{prefix}{stage}.png") as frame:
            w, h = frame.size
            return frame.crop((int(w * 0.32), int(h * 0.24), int(w * 0.63), int(h * 0.88))).convert("RGB")

    def same(first, *others):
        original = area(first)
        for stage in others:
            actual = area(stage)
            assert actual.size == original.size, stage
            assert not ImageChops.difference(original, actual).getbbox(), (first, stage)

    def green(stage):
        page = area(stage)
        colors = page.getcolors(65536)
        assert colors, stage
        return sum(n for n, (r, g, b) in colors if g > r + 36 and g > b + 16)

    same("Nav-fit", "Nav-back")
    same("Nav-next", "Nav-forward", "Again-resumed")
    assert area("Nav-fit").tobytes() != area("Nav-next").tobytes()
    assert area("Links-first").tobytes() != area("Links-jump").tobytes()
    assert area("Links-jump").tobytes() != area("Links-section").tobytes()
    same("Across-applied", "Across-redo", "Across-saved")
    assert green("Across-drag") and green("Across-applied")
    assert green("Across-undo") == 0
    same("Draft-autosave", "Recovered-recovered", "Recovered-saved")
    assert green("Draft-autosave")
    print("Windows views passed for navigation, restart, links, undo, redo and recovery")


def check_package(folder, prefix, renders):
    def sample(name):
        return folder / f"{prefix}{name}.pdf"

    original = folder / "Reading.pdf"
    assert sample("Links").read_bytes() == original.read_bytes()
    assert sample("Draft").read_bytes() == sample("Nav").read_bytes() == SCHEDULE.read_bytes()
    profile = folder / f"settings-{prefix}Draft"
    assert (profile / "recent.ron").is_file()
    assert not list(profile.rglob("draft.pdf"))
    check_marks(original, sample("Across"), "Highlight", GREEN, renders=renders)
    check_marks(SCHEDULE, sample("Draft-recovered"), "Highlight", GREEN,
                recovered=True, renders=renders)


def check_replay(folder, renders):
    expected = SELECTION.encode()
    assert (folder / "ExpectedCopy.txt").read_bytes() == expected
    for name in ("ClipCopy", "ClipReverse"):
        assert (folder / f"profile-final-{name}/copied.txt").read_bytes() == expected
    assert (folder / "profile-sblank1/copied.txt").read_bytes() == expected
    restricted = folder / "profile-final-RestrictedCopy"
    assert (restricted / "recent.ron").is_file()
    assert not (restricted / "copied.txt").exists()
    assert (folder / "profile-final-LinkSelection/copied.txt").read_text() == "Jump to page 3"
    assert (folder / "profile-final-LinkCancel/recent.ron").is_file()
    assert not (folder / "profile-final-LinkCancel/web.txt").exists()
    assert (folder / "profile-final-WebContinue/web.txt").read_text() == (
        "https://example.invalid/coast/notes?edition=2")
    geometry = []
    for name, kind, color in [
        ("AcrossHL", "Highlight", GREEN),
        ("DirectHighlight", "Highlight", (255, 212, 31)),
        ("AcrossUL", "Underline", (10, 77, 199)),
        ("AcrossStrike", "StrikeOut", (217, 23, 46)),
    ]:
        points = check_marks(folder / "Reading.pdf", folder / f"{name}.pdf", kind, color,
                             renders=renders)
        if geometry:
            assert geometry == points
        geometry = points
    check_font(folder / "FontPreview.pdf")
    check_font(folder / "ProtectedRescue.pdf", protected=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--renders", type=Path)
    parser.add_argument("--packaged-prefix")
    parser.add_argument("--replay", action="store_true")
    args = parser.parse_args()
    if not __debug__:
        parser.error("Run without -O so PDF checks remain enabled")
    if not (args.packaged_prefix or args.replay):
        parser.error("Specify --packaged-prefix or --replay")
    if args.packaged_prefix:
        check_frames(args.folder, args.packaged_prefix)
        check_package(args.folder, args.packaged_prefix, args.renders)
    if args.replay:
        check_replay(args.folder, args.renders)


if __name__ == "__main__":
    main()
