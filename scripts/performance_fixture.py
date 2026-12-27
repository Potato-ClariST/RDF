"""Build RDF's deterministic long-document performance fixture (no network or extra modules)."""
import argparse
from pathlib import Path
from random import Random
from zlib import compress


def fixture():
    items = [None, None, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
             b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>"]
    pages = []
    rng = Random(146)
    for page in range(1, 271):
        width, height = (800, 600) if page % 7 == 0 else (600, 800)
        resources = b"/Font << /A 3 0 R /B 4 0 R >>"
        body = [
            f"0.05 0.28 0.65 rg 42 {height-48} 27 6 re f",
            f"BT /B 12 Tf 42 {height-78} Td (FIELD REPORT     /     {page:03}) Tj ET",
            f"0.05 0.12 0.22 rg BT /B 25 Tf 42 {height-120} Td (Review ledger) Tj ET",
            f"BT /A 11 Tf 42 {height-150} Td (Record ID    FR-{page:04}      /      Cycle {page % 12 + 1:02}) Tj ET",
            f"0.76 0.80 0.87 RG 42 {height-171} m {width-42} {height-171} l S",
        ]
        if page % 20 == 0:
            # Distinct lossless page images exercise snapshot copying as well as scrolling.
            data = compress(rng.randbytes(480 * 390 * 3))
            items.append(b"<< /Type /XObject /Subtype /Image /Width 480 /Height 390 "
                         b"/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode "
                         b"/Length %d >>\nstream\n" % len(data) + data + b"\nendstream")
            resources += b" /XObject << /Scan %d 0 R >>" % len(items)
            body.append("q 480 0 0 390 42 30 cm /Scan Do Q")
        else:
            for row in range((height - 235) // 16):
                line = (f"{page:03}-{row:02}       Station {row % 8 + 1:02}    /    Archive check     "
                        f"Source {rng.randrange(100000, 999999)}       Inspection complete.")
                body.append(f"BT /A 10 Tf 42 {height-202-16*row} Td ({line}) Tj ET")
        body.append(f"0.09 0.23 0.47 rg BT /B 10 Tf 42 24 Td (Operations   /   {page:03}) Tj ET")
        data = compress("\n".join(body).encode("ascii"))
        items.append(b"<< /Filter /FlateDecode /Length %d >>\nstream\n" % len(data)
                     + data + b"\nendstream")
        stream = len(items)
        annotation = b""
        if page % 10 == 1:
            items.append(b"<< /Type /Annot /Subtype /Text /F 4 /Rect [530 503 550 523] "
                         b"/Contents (Follow up) >>")
            annotation = b"/Annots [%d 0 R]" % len(items)
        items.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 %d %d] /Resources << %s >> "
                     b"/Contents %d 0 R %s >>" % (width, height, resources, stream, annotation))
        pages.append(b"%d 0 R" % len(items))
    items[0] = b"<< /Type /Catalog /Pages 2 0 R >>"
    items[1] = b"<< /Type /Pages /Count 270 /Kids [" + b" ".join(pages) + b"] >>"
    data = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for idx, item in enumerate(items, start=1):
        offsets.append(len(data))
        data.extend(b"%d 0 obj\n" % idx + item + b"\nendobj\n")
    xref = len(data)
    data.extend(b"xref\n0 %d\n0000000000 65535 f \n" % (len(items) + 1))
    for offset in offsets:
        data.extend(b"%010d 00000 n \n" % offset)
    data.extend(b"trailer\n<< /Root 1 0 R /Size %d >>\nstartxref\n%d\n%%%%EOF\n"
                % (len(items) + 1, xref))
    return data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    path = parser.parse_args().destination
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("xb") as file:
        file.write(fixture())
    print(f"{path} ({path.stat().st_size:,} bytes)")
