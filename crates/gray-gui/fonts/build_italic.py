import math
import sys
from pathlib import Path

from fontTools.cu2qu import curve_to_quadratic
from fontTools.pens.boundsPen import BoundsPen
from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.ttLib.scaleUpem import scale_upem
from fontTools.ttLib.tables._g_l_y_f import GlyphCoordinates
from fontTools.varLib.instancer import instantiateVariableFont

FAMILY = "Gray Serif"
WEIGHTS = {"Regular": 400, "Medium": 500, "SemiBold": 600, "Bold": 700}
OPTICAL_SIZE = 16
SQUARENESS = 0.25
SMALLEST_ARC = 0.04
SCALE = 1.08
EM, ASCENT, DESCENT = 2048, 1984, 494
FEATURES = ["calt", "case", "ccmp", "frac", "kern", "lnum", "locl", "mark", "mkmk", "tnum", "zero"]
RANGES = [(0x20, 0x24F), (0x2B0, 0x3FF), (0x400, 0x52F), (0x1E00, 0x1EFF), (0x2000, 0x22FF), (0x2300, 0x232F), (0x25A0, 0x25FF)]


def cross(a, b):
    return a[0] * b[1] - a[1] * b[0]


def square(points):
    start, end, count = points[0], points[-1], len(points) - 2
    chord = [end[i] - start[i] for i in (0, 1)]
    if count < 2 or min(map(abs, chord)) < SMALLEST_ARC * EM:
        return points
    first = [points[1][i] - start[i] for i in (0, 1)]
    last = [points[-2][i] - end[i] for i in (0, 1)]
    turn = cross(first, last)
    if abs(turn) < math.sin(math.radians(70)) * math.hypot(*first) * math.hypot(*last):
        return points
    corners = cross(chord, last) / turn, cross(chord, first) / turn
    handle = 2 * count / 3
    if min(corners) <= handle:
        return points
    grown = [handle + (corner - handle) * SQUARENESS for corner in corners]
    near = tuple(start[i] + first[i] * grown[0] for i in (0, 1))
    far = tuple(end[i] + last[i] * grown[1] for i in (0, 1))
    return curve_to_quadratic([start, near, far, end], 0.5)


def redraw(glyph, table):
    coordinates, ends, flags = glyph.getCoordinates(table)
    overlap = flags[0] & 0x40
    drawn, drawn_flags, drawn_ends, first = [], [], [], 0
    for last in ends:
        contour = [(tuple(coordinates[i]), flags[i] & 1) for i in range(first, last + 1)]
        first = last + 1
        anchor = next((i for i, (_, on) in enumerate(contour) if on), None)
        if anchor is None:
            drawn += [point for point, _ in contour]
            drawn_flags += [on for _, on in contour]
        else:
            contour = contour[anchor:] + contour[: anchor + 1]
            run = [contour[0][0]]
            for point, on in contour[1:]:
                run.append(point)
                if on:
                    spline = square(run)
                    drawn += spline[:-1]
                    drawn_flags += [1] + [0] * (len(spline) - 2)
                    run = [point]
        drawn_ends.append(len(drawn) - 1)
    drawn_flags[0] |= overlap
    glyph.coordinates = GlyphCoordinates([(round(x), round(y)) for x, y in drawn])
    glyph.flags = bytearray(drawn_flags)
    glyph.endPtsOfContours = drawn_ends


def measure(font):
    glyphs, codes, heights = font.getGlyphSet(), font.getBestCmap(), []
    for letter in "xH":
        pen = BoundsPen(glyphs)
        glyphs[codes[ord(letter)]].draw(pen)
        heights.append(round(pen.bounds[3]))
    line, os2 = font["hhea"], font["OS/2"]
    line.ascent = os2.sTypoAscender = os2.usWinAscent = ASCENT
    line.descent = os2.sTypoDescender = -DESCENT
    os2.usWinDescent = DESCENT
    line.lineGap = os2.sTypoLineGap = 0
    os2.sxHeight, os2.sCapHeight = heights


def rename(font, style, weight):
    names = font["name"]
    notice, licence, link = (names.getDebugName(i) for i in (0, 13, 14))
    names.names = []
    plain = style in ("Regular", "Bold", "Italic")
    values = {
        0: f"{notice} Redrawn as {FAMILY} by the gray project.",
        1: FAMILY if plain else f"{FAMILY} {style}",
        2: style if plain else "Regular",
        3: f"1.000;GRAY;GraySerif-{style}",
        4: f"{FAMILY} {style}",
        5: "Version 1.000",
        6: f"GraySerif-{style}",
        13: licence,
        14: link,
        16: FAMILY,
        17: style,
    }
    for number, value in values.items():
        if value:
            names.setName(value, number, 3, 1, 0x409)
    font["OS/2"].usWeightClass = weight
    font["OS/2"].achVendID = "GRAY"
    font["OS/2"].fsSelection = font["OS/2"].fsSelection & ~0x61 | {"Regular": 0x40, "Bold": 0x20, "Italic": 0x01}.get(style, 0)
    font["head"].macStyle = {"Bold": 1, "Italic": 2}.get(style, 0)
    font["head"].fontRevision = 1.0


source, target = Path(sys.argv[1]), Path(sys.argv[2])
weights = {"Italic": 400} if TTFont(source)["post"].italicAngle else WEIGHTS
for style, weight in weights.items():
    font = instantiateVariableFont(TTFont(source), {"wght": weight, "opsz": OPTICAL_SIZE})
    options = Options()
    options.layout_features = FEATURES
    options.name_IDs = ["*"]
    subsetter = Subsetter(options)
    subsetter.populate(unicodes=[code for low, high in RANGES for code in range(low, high + 1)])
    subsetter.subset(font)
    for tag in ("STAT", "BASE"):
        if tag in font:
            del font[tag]
    scale_upem(font, round(EM * SCALE))
    font["head"].unitsPerEm = EM
    glyphs = font["glyf"]
    for name in font.getGlyphOrder():
        if glyphs[name].numberOfContours > 0:
            redraw(glyphs[name], glyphs)
    for name in font.getGlyphOrder():
        glyphs[name].recalcBounds(glyphs)
        font["hmtx"][name] = font["hmtx"][name][0], getattr(glyphs[name], "xMin", 0)
    measure(font)
    rename(font, style, weight)
    font.save(target / f"GraySerif-{style}.ttf")
