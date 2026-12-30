"""Read generated synthetic forms with independent pypdf and Poppler engines."""
import hashlib
import argparse
import subprocess
from io import BytesIO
from pathlib import Path
from decimal import Decimal
from pypdf import PdfReader, PdfWriter
from PIL import Image, ImageChops

HERE = Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--fixtures", type=Path, default=HERE / "fixtures", help="RDF synthetic forms directory")
parser.add_argument("--external-dir", type=Path, default=HERE / "external", help="Cross-reader fixture directory")
action = parser.add_mutually_exclusive_group()
action.add_argument("--external", action="store_true", help="Require pypdf External and corrected files")
action.add_argument("--prepare-external", action="store_true", help="Make a new synthetic External.pdf")
args = parser.parse_args()
FIX = args.fixtures
SOURCE = FIX / "Harbour.pdf"
FILES = [FIX / (n + ".pdf") for n in ["Template", "Completed", "Revised"]]
sha = hashlib.sha256(SOURCE.read_bytes()).hexdigest()


def image(path, n=1):
    data = subprocess.run(["pdftoppm", "-cropbox", "-r", "144", "-png", "-f", str(n), "-l", str(n),
                           "-singlefile", str(path)], capture_output=True, check=True).stdout
    return Image.open(BytesIO(data)).convert("RGB")


def fields(page):
    return [ref.get_object() for ref in page.get("/Annots", []) if ref.get_object()["/Subtype"] == "/Widget"]


def verify(path, expected, values):
    pdf = PdfReader(path)
    assert len(pdf.pages) == 3
    page = pdf.pages[0]
    assert page["/Annots"][0].get_object()["/Subtype"] == "/Link"
    widgets = fields(page)
    assert [w["/T"] for w in widgets] == expected, path
    acro = pdf.trailer["/Root"]["/AcroForm"]
    assert [r.get_object()["/T"] for r in acro["/Fields"]] == expected + ["Visitor"]
    assert not fields(pdf.pages[1])
    assert [w["/T"] for w in fields(pdf.pages[2])] == ["Visitor"]
    assert pdf.pages[2].rotation == 90
    assert "/XFA" not in acro and "/CO" not in acro
    assert "/OpenAction" not in pdf.trailer["/Root"]
    allfields = {w["/T"]: w for w in widgets}
    for name, field in allfields.items():
        assert field["/FT"] == ("/Btn" if name == "Agreement" else "/Tx")
        assert field["/Ff"] & 1 == (1 if name in ("Total", "Average") else 0)
        assert field["/Ff"] & 2 == (2 if name in ("Price", "Contact") else 0)
        assert "/AA" not in field and "/A" not in field and "/JS" not in field
        assert field["/AP"]["/N"]
        if name in ("Price", "Fee", "Total", "Average"):
            rule = field["/RDFRule"]
            assert rule["/Version"] == 1
            if name in ("Price", "Fee"):
                assert rule["/Mode"] == "/Number"
                assert rule["/Min"] == "0" and rule["/Max"] == "1000"
            else:
                assert rule["/Mode"] == ("/Sum" if name == "Total" else "/Average")
                assert [r.get_object()["/T"] for r in rule["/Inputs"]] == ["Price", "Fee"]
        if values:
            assert field["/V"] == values[name], (name,field.get("/V"),values[name])
        else:
            assert field.get("/V","") in ("", "/Off")
    if values:
        total = Decimal(allfields["Price"]["/V"]) + Decimal(allfields["Fee"]["/V"])
        assert total == Decimal(allfields["Total"]["/V"])
        assert total / 2 == Decimal(allfields["Average"]["/V"])
    print(path.name, "native widget order", expected, "all range, reference and calculated values verified")
    return allfields


def difference(first, second, field):
    x0, y0, x1, y1 = (float(v) for v in field["/Rect"])
    area = (round(2*(x0-20))+2, round(2*(740-y1))+2, round(2*(x1-20))-2, round(2*(740-y0))-2)
    delta = ImageChops.difference(first.crop(area),second.crop(area))
    pixels = delta.get_flattened_data() if hasattr(delta, "get_flattened_data") else delta.getdata()
    return sum(max(p)>40 for p in pixels)


source = PdfReader(SOURCE)
assert not source.get_fields()
assert len(source.pages) == 3
order = ["Fee", "Price", "Contact", "Total", "Average", "Agreement"]
values = {"Contact":"Ada", "Price":"41.25", "Fee":"0.75","Total":"42","Average":"21","Agreement":"/Yes"}
blank = verify(FILES[0], order, None)
completed = verify(FILES[1], order, values)
revised = verify(FILES[2], ["Price","Fee",*order[2:]], dict(values, Price="47.25", Total="48", Average="24"))
first, second, third = [image(path) for path in FILES]
assert first.size == second.size == third.size == (1120,1440)
for name in order:
    bounds = [list(map(float, forms[name]["/Rect"])) for forms in (blank, completed, revised)]
    assert all(len(row) == 4 for row in bounds)
    drift = max(max(coords)-min(coords) for coords in zip(*bounds))
    assert drift <= 0.001, (name, drift)
    filled = difference(first,second,blank[name])
    changed = difference(second,third,blank[name])
    assert filled > 10, (name,filled)
    if name in ("Price","Total","Average"):
        assert changed > 10, (name,changed)
    else:
        assert changed == 0, (name,changed)
    print(name, f"{filled} changed pixels when filled, {changed} after source update, max drift {drift:.6f} pt")
assert ImageChops.difference(image(SOURCE,2),image(FILES[-1],2)).getbbox() is None
assert image(FILES[0],3).size == (1440,1120)
assert hashlib.sha256(SOURCE.read_bytes()).hexdigest() == sha
print("PASS", sha, "original unchanged, scan page untouched, no script actions, visible recalculation")

if args.prepare_external or args.external:
    other = args.external_dir
    source = other / "External.pdf"
    corrected = other / "Corrected.pdf"
    if args.prepare_external:
        other.mkdir(parents=True, exist_ok=True)
        writer = PdfWriter(clone_from=FILES[1])
        writer.update_page_form_field_values(writer.pages[0], {"Price":"47.25"}, auto_regenerate=False)
        with source.open("xb") as out:
            writer.write(out)
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    external = {w["/T"]:w for w in fields(PdfReader(source).pages[0])}
    assert [external[n]["/V"] for n in ["Price","Fee","Total","Average"]] == ["47.25","0.75","42","21"]
    if args.prepare_external:
        print("PASS", digest, "prepared external stale result fixture", source)
        raise SystemExit(0)
    updated = verify(corrected, order, dict(values, Price="47.25", Total="48", Average="24"))
    before, after = image(source), image(corrected)
    assert before.size == after.size
    for name in order:
        changed = difference(before, after, updated[name])
        assert (changed > 10 if name in ("Total","Average") else changed == 0), (name,changed)
        print(name, changed, "pixels changed on explicit recalculation")
    assert hashlib.sha256(source.read_bytes()).hexdigest() == digest
    print("PASS", digest, "external source unchanged and both results refreshed")
