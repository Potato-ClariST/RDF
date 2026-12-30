"""Prepare synthetic organizer fixtures and check PDF outputs independently.

With reportlab, pypdf, Pillow and pdftoppm installed:
    python scripts/verify_organizer.py QA --prepare
    python scripts/verify_organizer.py QA --verify QA/merged.pdf --expect A2,A3,B3,B4,A1
    python scripts/verify_organizer.py QA --prepare-stress
    python scripts/verify_organizer.py QA --verify-stress QA/Atlas-分割

Only use these fixtures and their edited copies. Never overwrite the originals.
"""

import argparse
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path

from PIL import ImageChops
from pypdf import PdfReader
from reportlab.lib.colors import HexColor
from reportlab.pdfbase.pdfdoc import PDFString
from reportlab.pdfgen.canvas import Canvas

from verify_editing import render


FILES = {"A": "Strand-A.pdf", "B": "Ridge-B.pdf"}
MANIFEST = "organizer-sources.json"
SITES = {
    "A": (
        "Tide pools", "The sandbar", "Seagrass meadow", "The estuary",
        "Outer harbour", "Salt marsh", "The headland",
    ),
    "B": ("Red sandstone", "The saddle", "High plateau", "Summit trail"),
}
COLORS = {
    "A": ("#134653", "#287F8C", "#68B8B1", "#E1F1E8", "#FFCB83", "#F5F8F4"),
    "B": ("#51273E", "#A34947", "#DC845B", "#F8D9B1", "#FFD583", "#FBF5EC"),
}
PAGES = {s: [f"{s}{i}" for i in range(1, len(sites) + 1)] for s, sites in SITES.items()}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def next_stop(key):
    group = PAGES[key[0]]
    return group[int(key[1:]) % len(group)]


def draw_landscape(c, key, width, height):
    """Three vector silhouettes, with a different profile at each site."""
    series, index = key[0], int(key[1:])
    dark, mid, light, sky, sun, _ = map(HexColor, COLORS[series])
    c.saveState()
    c.translate(0, 236)
    c.scale(width, height - 236)
    c.setFillColor(sky)
    c.rect(0, 0, 1, 1, fill=1, stroke=0)
    c.setFillColor(sun)
    cy = 0.56 + 0.045 * (index % 3)
    radius = 0.123 * width / (height - 236)
    c.ellipse(0.632, cy - radius, 0.878, cy + radius, fill=1, stroke=0)
    for k, fill in enumerate((light, mid, dark)):
        c.setFillColor(fill)
        path = c.beginPath()
        base = 0.27 - k * 0.083
        d = (index * (k + 1) % 5 - 2) * 0.027
        path.moveTo(0, 0)
        path.lineTo(0, base)
        if series == "A":
            path.curveTo(0.33, base - 0.13 + d, 0.47, base + 0.2, 0.66, base + d)
            path.curveTo(0.78, base - 0.08, 0.91, base + 0.11 + d, 1, base + 0.13)
        else:
            for x, ridge in ((0.2, 0.03), (0.37, -0.05), (0.53, 0.11), (0.6, 0.08),
                             (0.75, 0.30), (0.86, 0.17), (1, 0.24)):
                path.lineTo(x + (d if x < 1 else 0), base + ridge * (1 - 0.22 * k))
        path.lineTo(1, 0)
        path.close()
        c.drawPath(path, fill=1, stroke=0)
    c.restoreState()


def draw_page(c, key, field_name, linked=True):
    series, index = key[0], int(key[1:])
    title = SITES[series][index - 1]
    family = "Strand" if series == "A" else "Ridge"
    location = "Coastal" if series == "A" else "Alpine"
    landscape = key in {"A2", "A5", "A7", "B2", "B3"}
    w, h = (760, 560) if landscape else (560, 760)
    ink, accent, _, snow, _, paper = map(HexColor, COLORS[series])
    c.setPageSize((w, h))
    c.bookmarkPage(key)
    c.addOutlineEntry(f"{key} / {title}", key)
    c.setFillColor(paper)
    c.rect(0, 0, w, h, fill=1, stroke=0)
    draw_landscape(c, key, w, h)

    c.setFillColor(ink)
    c.setFont("Helvetica-Bold", 12)
    c.drawString(38, h - 40, f"{family.upper()}    /    FIELD ATLAS")
    c.drawRightString(w - 38, h - 40, f"{index:02}    /    {len(SITES[series]):02}")
    c.setFont("Helvetica-Bold", 118 if landscape else 164)
    c.drawString(32, 236 + (h - 236) * 0.405, key)
    c.setFont("Helvetica-Bold", 28)
    c.drawString(38, 183, title)
    c.setFont("Helvetica", 13)
    c.drawString(38, 158, f"{location} field notes    /    {family} collection")
    c.setStrokeColor(accent)
    c.setLineWidth(0.6)
    c.line(38, 137, w - 38, 137)

    c.setFont("Helvetica-Bold", 10)
    c.drawString(38, 113, "SURVEY REFERENCE")
    c.acroForm.textfield(
        name=field_name, tooltip=f"Reference for {key}", value=f"{family} / {key}",
        x=38, y=66, width=w - 248, height=34, fontName="Helvetica", fontSize=14,
        textColor=ink, borderColor=accent, fillColor=paper, borderWidth=1,
    )
    target = next_stop(key)
    c.setFillColor(ink)
    c.roundRect(w - 188, 66, 150, 34, 7, fill=1, stroke=0)
    c.setFillColor(snow)
    c.setFont("Helvetica-Bold", 11)
    c.drawString(w - 174, 79, "NEXT SITE")
    c.drawRightString(w - 54, 79, f"{target}   >")
    if linked:
        c.linkAbsolute(f"Visit {target}", target, (w - 188, 66, w - 38, 100), thickness=0)
    c.setFillColor(ink)
    c.setFont("Helvetica", 11)
    c.drawString(66, 28, "Field note")
    c.drawRightString(w - 38, 28, "RDF    /    FIELD ATLAS")
    c.textAnnotation(
        f"Check the survey record for {key} / {title}.",
        Rect=(38, 22, 58, 42), Color=(1, 0.77, 0.24), T=PDFString("Survey team"),
    )
    c.showPage()


def fixture(series):
    stream = BytesIO()
    c = Canvas(stream, invariant=1, pageCompression=1)
    c.setTitle(FILES[series][:-4])
    c.setAuthor("RDF / Field Atlas")
    for key in PAGES[series]:
        # Deliberately collide between the two files. Merging must keep
        # the two independent fields editable and retain both values.
        draw_page(c, key, f"reference_{int(key[1:]):02}")
    c.save()
    return stream.getvalue()


def prepare(folder):
    payloads = {name: fixture(series) for series, name in FILES.items()}
    digests = {name: sha256(body).hexdigest() for name, body in payloads.items()}
    payloads[MANIFEST] = json.dumps(digests, indent=2, sort_keys=True).encode("ascii")
    folder.mkdir(parents=True, exist_ok=True)
    for name, body in payloads.items():
        path = folder / name
        if path.exists():
            require(path.read_bytes() == body, f"Refusing to replace {path}. Use a new folder.")
    for name, body in payloads.items():
        path = folder / name
        if not path.exists():
            with path.open("xb") as stream:
                stream.write(body)
        print(f"Prepared {path}")


def check_sources(folder):
    manifest = json.loads((folder / MANIFEST).read_text(encoding="ascii"))
    for name in FILES.values():
        digest = sha256((folder / name).read_bytes()).hexdigest()
        require(digest == manifest[name], f"Changed source file: {name}")


def reference(item):
    ref = getattr(item, "indirect_reference", item)
    require(hasattr(ref, "idnum"), "Expected an indirect PDF object")
    return ref.idnum, ref.generation


def annotations(page, kind):
    return [
        obj.get_object() for obj in page["/Annots"]
        if obj.get_object()["/Subtype"] == kind
    ]


def same_rect(first, second):
    return len(first) == len(second) == 4 and all(
        abs(float(x) - float(y)) < 0.001 for x, y in zip(first, second)
    )


def check_links(reader, refs, links, original, key, positions):
    target = next_stop(key)
    # A destination omitted by extraction can be dropped. A live jump
    # should never become a jump into another source or an orphaned page.
    if target not in positions:
        require(not links or (len(links) == 1 and "/Dest" not in links[0]
                              and "/A" not in links[0]), f"{key}: stale link to {target}")
        return 0
    require(len(links) == 1, f"{key}: expected one link to {target}")
    link = links[0]
    require(same_rect(link["/Rect"], original["/Rect"]), f"{key}: link rectangle moved")
    if "/Dest" in link:
        destination = link["/Dest"]
    else:
        require("/A" in link and link["/A"]["/S"] == "/GoTo", f"{key}: link is not a page jump")
        destination = link["/A"]["/D"]
    if isinstance(destination, str):
        named = reader.named_destinations.get(str(destination))
        actual = reader.get_destination_page_number(named) if named else None
    else:
        require(isinstance(destination, list) and len(destination) > 1,
                f"{key}: malformed link destination")
        actual = refs.get(reference(destination[0]))
    require(actual == positions[target], f"{key}: incorrect link to {target}, got index {actual}")
    return 1


def check_bookmarks(reader, positions):
    expected = {
        f"{key} / {SITES[key[0]][int(key[1:]) - 1]}": pos for key, pos in positions.items()
    }
    found = set()

    def walk(outline):
        for i, item in enumerate(outline):
            if isinstance(item, list):
                walk(item)
                continue
            name = str(item["/Title"])
            number = reader.get_destination_page_number(item)
            group = i + 1 < len(outline) and isinstance(outline[i + 1], list)
            if name not in expected and group:
                # Mergers may add a grouping heading for each source.
                require(number is None or 0 <= number < len(positions),
                        f"Bad outline group: {name}")
                continue
            require(name in expected, f"Unexpected bookmark: {name}")
            require(name not in found, f"Duplicate bookmark: {name}")
            require(number == expected[name], f"{name}: bookmark targets index {number}")
            found.add(name)

    walk(reader.outline)
    require(expected.keys() == found, f"Missing bookmarks: {sorted(expected.keys() - found)}")


def check_forms(reader, widgets):
    """Walk the actual /Fields tree and match each leaf with a page widget."""
    root = reader.trailer["/Root"]
    require("/AcroForm" in root, "No AcroForm catalog")
    form = root["/AcroForm"]
    seen, leaves, names = set(), set(), {}
    defaults = {k: form[k] for k in ("/DA", "/DR") if k in form}

    def visit(ref, parent, name, inherited):
        identity = reference(ref)
        require(identity not in seen, "Repeated field or /Kids cycle")
        seen.add(identity)
        node = ref.get_object()
        if parent is not None:
            require("/Parent" in node and reference(node.raw_get("/Parent")) == parent,
                    f"{name}: wrong field parent")
        else:
            require("/Parent" not in node, "Root field still has a parent")
        if "/T" in node:
            name = ".".join(filter(None, (name, str(node["/T"]))))
        values = inherited.copy()
        values.update({k: node[k] for k in ("/FT", "/V", "/Ff", "/DA", "/DR") if k in node})
        if "/Kids" in node and node["/Kids"]:
            for child in node["/Kids"]:
                visit(child, identity, name, values)
            return
        require(identity in widgets, f"{name}: field has no matching page widget")
        key, expected = widgets[identity]
        require(name and name not in names, f"{key}: duplicate or missing field name: {name}")
        require(values.get("/FT") == "/Tx" and not int(values.get("/Ff", 0)) & 1,
                f"{key}: field {name} is no longer editable text")
        require(values.get("/V") == expected, f"{key}: incorrect field value for {name}")
        require("/AP" in node and node["/AP"]["/N"].get_data(), f"{key}: missing appearance")
        # A preserved appearance alone does not mean an edited value can render.
        tokens = str(values.get("/DA", "")).split()
        require("Tf" in tokens and tokens.index("Tf") >= 2, f"{key}: invalid default appearance")
        font = tokens[tokens.index("Tf") - 2]
        resources = values.get("/DR", {})
        require("/Font" in resources and font in resources["/Font"]
                and resources["/Font"][font].get("/Type") == "/Font",
                f"{key}: missing font {font} for future edits")
        leaves.add(identity)
        names[name] = expected

    for field in form["/Fields"]:
        visit(field, None, "", defaults)
    require(leaves == widgets.keys(), "Missing page widgets in the AcroForm tree")
    fields = reader.get_fields() or {}
    for name, expected in names.items():
        require(name in fields and fields[name].get("/V") == expected,
                f"Field not independently readable by name: {name}")


def verify(folder, output, expected):
    keys = [part.strip().upper() for part in expected.split(",")]
    positions = {key: i for i, key in enumerate(keys)}
    require(len(positions) == len(keys), "Expected sequence repeats a source page")
    require(set(keys) <= set(PAGES["A"] + PAGES["B"]), "Page keys must be A1-A7 or B1-B4")
    check_sources(folder)
    originals = {s: PdfReader(folder / name) for s, name in FILES.items()}
    reader = PdfReader(output)
    require(len(reader.pages) == len(keys), f"Expected {len(keys)} pages, got {len(reader.pages)}")
    refs = {reference(page): i for i, page in enumerate(reader.pages)}
    require(len(refs) == len(keys), "Repeated page object in page tree")

    widgets = {}
    jumps = 0
    for i, key in enumerate(keys):
        number = int(key[1:])
        original = originals[key[0]].pages[number - 1]
        page = reader.pages[i]
        text = page.extract_text().split()
        require(key in text and text == original.extract_text().split(),
                f"Output page {i + 1} must contain exactly the text of {key}")
        require(same_rect(original.mediabox, page.mediabox)
                and same_rect(original.cropbox, page.cropbox)
                and page.rotation == original.rotation and page.user_unit == original.user_unit,
                f"{key}: page dimensions, crop or rotation changed")
        require("/Annots" in page, f"{key}: annotations were lost")
        for ref in page["/Annots"]:
            obj = ref.get_object()
            if "/P" in obj:
                require(reference(obj.raw_get("/P")) == reference(page),
                        f"{key}: incorrect page reference on {obj['/Subtype']}")
        notes = annotations(page, "/Text")
        prior_note, = annotations(original, "/Text")
        require(len(notes) == 1 and notes[0]["/Contents"] == prior_note["/Contents"]
                and notes[0].get("/T") == prior_note.get("/T")
                and same_rect(notes[0]["/Rect"], prior_note["/Rect"]),
                f"{key}: note missing, moved or changed")
        fields = annotations(page, "/Widget")
        prior_field, = annotations(original, "/Widget")
        require(len(fields) == 1 and same_rect(fields[0]["/Rect"], prior_field["/Rect"]),
                f"{key}: widget missing or moved")
        identity = reference(fields[0])
        require(identity not in widgets, f"{key}: widget shared across output pages")
        widgets[identity] = (key, prior_field["/V"])
        prior_link, = annotations(original, "/Link")
        jumps += check_links(reader, refs, annotations(page, "/Link"), prior_link, key, positions)
    check_bookmarks(reader, positions)
    check_forms(reader, widgets)

    # Only render pages after establishing the synthetic identity and geometry.
    for number, key in enumerate(keys, 1):
        before = render((folder / FILES[key[0]]).resolve(), int(key[1:]))
        after = render(output.resolve(), number)
        require(before.size == after.size, f"{key}: pixel dimensions changed")
        box = ImageChops.difference(before, after).getbbox()
        require(box is None, f"{key}: changed pixels at 120 dpi within {box}")
    check_sources(folder)
    print(f"Verified {output}: {','.join(keys)}")
    print(f"Exact text and pixels on every page. Both originals unchanged. "
          f"Bookmarks={len(keys)} Links={jumps} Notes={len(keys)} Fields={len(widgets)}")


# A repeated blank page can hide missing or transposed sheets.
STRESS_COUNT = 1600


def prepare_stress(folder):
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / "Atlas.pdf"
    buffer = BytesIO()
    canvas = Canvas(buffer, invariant=1, pageCompression=1)
    for n in range(1, STRESS_COUNT + 1):
        w, h = (700, 540) if n % 3 == 0 else (540, 700)
        canvas.setPageSize((w, h))
        key = ("A" if n % 2 else "B") + str(n)
        colors = COLORS[key[0]]
        canvas.setFillColor(HexColor(colors[-1]))
        canvas.rect(0, 0, w, h, fill=1, stroke=0)
        draw_landscape(canvas, key, w, h)
        canvas.setFillColor(HexColor(colors[0]))
        canvas.setFont("Helvetica-Bold", 84)
        canvas.drawString(31, 106, f"{n:04}")
        canvas.setFont("Helvetica-Bold", 14)
        canvas.drawString(38, 68, "FIELD ATLAS    /    " + ("COAST" if n % 2 else "RIDGE"))
        canvas.drawRightString(w - 38, 68, f"{n:04}    /    {STRESS_COUNT}")
        canvas.showPage()
    canvas.save()
    data = buffer.getvalue()
    with path.open("xb") as f:
        f.write(data)
    print(f"Wrote {path} ({STRESS_COUNT} distinct pages), SHA-256 {sha256(data).hexdigest()}")


def verify_stress(folder, outputs):
    path = folder / "Atlas.pdf"
    data = path.read_bytes()
    reader = PdfReader(BytesIO(data))
    require(len(reader.pages) == STRESS_COUNT, "Expected the generated atlas")
    outputs = sorted(outputs.glob("*.pdf"))
    require(len(outputs) == STRESS_COUNT, "Unexpected file count")
    seen = set()
    samples = {1, 2, 3, 399, 400, 401, 799, 800, 801, 1598, 1599, 1600}
    for i, item in enumerate(outputs, 1):
        require(item.name == f"Atlas-{i:04}.pdf", f"Incorrect name at {i}")
        result = PdfReader(item)
        require(len(result.pages) == 1, f"{item.name} should contain one page")
        before, after = reader.pages[i - 1], result.pages[0]
        label = after.extract_text()
        require(label == before.extract_text() and label.startswith(f"{i:04}"), f"Wrong text on {i}")
        require(before.mediabox == after.mediabox and before.cropbox == after.cropbox
                and before.rotation == after.rotation, f"Geometry changed on {i}")
        commands = after.get_contents().get_data()
        require(before.get_contents().get_data() == commands, f"Content changed on {i}")
        seen.add(sha256(commands).digest())
        if i in samples:
            left, right = render(path.resolve(), i), render(item.resolve(), 1)
            require(left.size == right.size and ImageChops.difference(left, right).getbbox() is None,
                    f"Different rendered page at {i}")
    require(len(seen) == STRESS_COUNT, "Repeated sheet in atlas")
    require(data == path.read_bytes(), "Atlas changed")
    print(f"Checked {len(seen)} different sheets and {len(samples)} pixel comparisons at 120 dpi.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="Folder containing the two synthetic PDFs")
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--prepare", action="store_true", help="Create fixtures without overwriting")
    action.add_argument("--verify", type=Path, metavar="PDF", help="Check an edited synthetic output")
    action.add_argument("--prepare-stress", action="store_true", help="Generate 1,600 distinct sheets")
    action.add_argument("--verify-stress", type=Path, metavar="DIR", help="Check the split atlas")
    parser.add_argument("--expect", metavar="ORDER", help="Comma-separated source keys, e.g. A2,B1,A1")
    args = parser.parse_args()
    if (args.prepare_stress or args.verify_stress) and args.expect:
        parser.error("--expect requires --verify")
    if args.prepare_stress:
        prepare_stress(args.folder)
    elif args.verify_stress:
        verify_stress(args.folder, args.verify_stress)
    elif args.prepare:
        if args.expect:
            parser.error("--expect requires --verify")
        prepare(args.folder)
    else:
        if not args.expect:
            parser.error("--verify requires --expect")
        output = args.verify
        if not output.exists() and output.parent == Path("."):
            output = args.folder / output
        verify(args.folder, output, args.expect)


if __name__ == "__main__":
    main()
