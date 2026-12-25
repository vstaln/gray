import math
from pathlib import Path

from fontTools.ttLib import TTFont

HERE = Path(__file__).parent
ANGLE = 10
FAMILIES = {"GraySans": "Gray Sans", "Inter": "Inter"}
STYLES = {"Regular": "Italic", "Bold": "Bold Italic"}


def slant(font):
    lean = math.tan(math.radians(ANGLE))
    table, metrics = font["glyf"], font["hmtx"]
    for name in font.getGlyphOrder():
        glyph = table[name]
        if glyph.isComposite():
            for part in glyph.components:
                if hasattr(part, "x"):
                    part.x += round(part.y * lean)
        elif glyph.numberOfContours > 0:
            points = glyph.coordinates
            for i, (x, y) in enumerate(points):
                points[i] = round(x + y * lean), y
    for name in font.getGlyphOrder():
        glyph = table[name]
        glyph.recalcBounds(table)
        metrics[name] = metrics[name][0], getattr(glyph, "xMin", 0)


def rename(font, family, style):
    names = font["name"]
    for code, text in {
        1: family,
        2: style,
        3: f"{family} {style}",
        4: f"{family} {style}",
        6: f"{family}-{style}".replace(" ", ""),
    }.items():
        names.setName(text, code, 3, 1, 0x409)
    names.names = [n for n in names.names if n.nameID not in (16, 17)]
    font["post"].italicAngle = -ANGLE
    font["head"].macStyle |= 2
    font["OS/2"].fsSelection = font["OS/2"].fsSelection & ~0x40 | 1


for file, family in FAMILIES.items():
    for weight, style in STYLES.items():
        font = TTFont(HERE / f"{file}-{weight}.ttf")
        slant(font)
        rename(font, family, style)
        for hint in ("fpgm", "prep", "cvt "):
            if hint in font:
                del font[hint]
        for name in font.getGlyphOrder():
            font["glyf"][name].removeHinting()
        font.save(HERE / f"{file}-{style.replace(' ', '')}.ttf")
