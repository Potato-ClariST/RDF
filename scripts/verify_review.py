"""Independent checks for the Windows review fixtures and optional UI evidence."""
import argparse
from pathlib import Path

from PIL import Image, ImageChops
from pypdf import PdfReader

from verify_editing import render


def text(path):
    return [page.extract_text().strip() for page in PdfReader(path, strict=True).pages]


def check_thread(path, page_number, replies):
    reader = PdfReader(path, strict=True)
    assert len(reader.pages) == 3
    page = reader.pages[page_number - 1]
    parent, *children = page["/Annots"]
    assert len(children) == len(replies), (path, len(children))
    assert "/IRT" not in parent.get_object()
    assert parent.get_object()["/Subtype"] == "/Text"
    assert parent.get_object()["/T"] == ["Chris", "阿明"][page_number - 1]
    for child, expected in zip(children, replies, strict=True):
        data = child.get_object()
        assert data["/Subtype"] == "/Text" and data["/RT"] == "/R"
        assert data.raw_get("/IRT") == parent
        assert data.raw_get("/P") == page.indirect_reference
        assert (data["/T"], data["/Contents"]) == expected
        assert data["/F"] & 32 and not data["/F"] & 4
    assert reader.pages[2]["/Annots"][0].get_object()["/F"] & 128


def check_rendering(before, after):
    for number in [1, 2, 3]:
        a, b = render(before, number), render(after, number)
        assert a.size == b.size
        assert not ImageChops.difference(a, b).getbbox(), (before, after, number)


def inspect_summary(path, filtered=False):
    reader = PdfReader(path, strict=True)
    assert len(reader.pages) == 1
    page = reader.pages[0]
    assert abs(float(page.mediabox.width) - 595) < 1
    assert abs(float(page.mediabox.height) - 842) < 1
    result = "".join(page.extract_text().split())
    expected = ["批註摘要", "Comments.pdf", "Chris", "Confirmpapersize",
                "回覆", "小文", "確認使用A4", "Paperapproved"]
    later = ["原頁2", "阿明", "請核對顏色與備註", "原頁3", "方框", "未附文字"]
    if filtered:
        assert not any(value in result for value in later)
    else:
        expected.extend(later)
    positions = [result.index(value) for value in expected]
    assert positions == sorted(positions)
    assert render(path, 1).convert("L").getextrema()[0] < 180


def check_comments(folder, ui=False):
    original = folder / "Comments.pdf"
    saved = folder / "CommentsAfter.pdf"
    initial = ("小文", "確認使用 A4\nPaper approved")
    check_thread(original, 1, [initial])
    check_thread(original, 2, [])
    check_thread(saved, 1, [initial])
    check_thread(saved, 2, [("小文", "已核對，謝謝。")])
    check_rendering(original, saved)
    inspect_summary(folder / "Summary.pdf")
    if ui:
        edited = folder / "VerifiedReply.pdf"
        check_thread(edited, 1, [initial, ("小青", "請補上紙張尺寸")])
        check_rendering(original, edited)
        inspect_summary(folder / "ApprovedOnly.pdf", filtered=True)
    print("Verified reply ownership, authors, Unicode text, page rendering and summary")


def check_edits(folder):
    first = "Cat Cats scatter cat CAT Cat"
    second = "Cat walk Catapult cat"
    once = "Dog Cats scatter cat CAT Cat"
    twice = "Dog Cats scatter cat CAT Dog"
    assert text(folder / "Filters.pdf") == [first, second]
    for i, expected in enumerate(([once, second], [twice, second],
                                  [twice, "Dog walk Catapult cat"])):
        assert text(folder / f"FilteredOut{i}.pdf") == expected
    print("Verified the one-hit, page and document replacement scopes")


def rgba(path):
    with Image.open(path) as image:
        return image.convert("RGBA")


def check_images(folder, references, transfer):
    for angle in [0, 90, 180, 270]:
        for key, name in [("P", "photo"), ("S", "snapshot")]:
            base = folder / f"profile-vis11-{key}View{angle}"
            original = rgba(base / "clipboard.png")
            actual = rgba(base / transfer)
            assert actual.size == original.size and actual.tobytes() == original.tobytes()
            expected = rgba(references / f"expected-{name}-{angle}.png")
            assert actual.size == expected.size
            if key == "P":
                assert actual.tobytes() == expected.tobytes()
            else:
                # The fixture has sharp, unfiltered red and blue blocks.
                # PDFium resamples their boundary. Require exact flat interiors.
                assert actual.getpixel((actual.width // 2, actual.height // 2)) == (0, 0, 0, 255)
                actual = actual.rotate(angle, expand=True)
                expected = expected.rotate(angle, expand=True)
                for y in range(actual.height):
                    for x in range(actual.width):
                        if min(abs(x - 25), abs(x - 225), abs(y - 50),
                               abs(y - 100), abs(y - 150)) <= 2:
                            continue
                        assert actual.getpixel((x, y)) == expected.getpixel((x, y)), (angle, x, y)
                delta = ImageChops.difference(actual.convert("RGB"), expected.convert("RGB"))
                assert sum(delta.convert("L").histogram()[1:]) <= actual.width * actual.height / 50
    for name in ("SnapCancel", "PicDenyA", "NoSnap"):
        profile = folder / f"profile-vis11-{name}"
        assert profile.is_dir() and not (profile / "clipboard.png").exists()
    print("Verified four rotated pictures and snapshots, cancellation and copy restrictions")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--ui", action="store_true", help="Also check the Windows UI save cases")
    parser.add_argument("--images", type=Path, help="Directory of reference image fixtures")
    parser.add_argument("--transfer", choices=["dataobject.png", "pasted.png"], default="dataobject.png")
    args = parser.parse_args()
    check_comments(args.folder, args.ui)
    if args.ui:
        check_edits(args.folder)
    if args.images:
        check_images(args.folder, args.images, args.transfer)
