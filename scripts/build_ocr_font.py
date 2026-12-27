"""Reproduce src/search.ttf with fontTools. No system font is redistributed."""

from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen


def main():
    # The original em cell supplies stable metrics in invisible text mode.
    font = FontBuilder(1000, isTTF=True)
    font.setupGlyphOrder([".notdef", "cell"])
    font.setupCharacterMap({0x2588: "cell"})
    pen = TTGlyphPen(None)
    blank = pen.glyph()
    pen.moveTo((0, -200))
    pen.lineTo((0, 800))
    pen.lineTo((1000, 800))
    pen.lineTo((1000, -200))
    pen.closePath()
    font.setupGlyf({".notdef": blank, "cell": pen.glyph()})
    font.setupHorizontalMetrics({".notdef": (1000, 0), "cell": (1000, 0)})
    font.setupHorizontalHeader(ascent=800, descent=-200)
    font.setupNameTable({
        "familyName": "RDF Search",
        "styleName": "Regular",
        "psName": "RDFSearch",
        "fullName": "RDF Search",
    })
    font.setupOS2(
        sTypoAscender=800, sTypoDescender=-200,
        usWinAscent=800, usWinDescent=200, fsType=0,
    )
    font.setupPost()
    font.font["head"].created = font.font["head"].modified = 3850070400
    font.font.recalcTimestamp = False
    font.save(Path(__file__).resolve().parents[1] / "src" / "search.ttf")


if __name__ == "__main__":
    main()
