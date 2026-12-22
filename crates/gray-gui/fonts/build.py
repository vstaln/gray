import math
import sys
from pathlib import Path

from fontTools.cu2qu import curve_to_quadratic
from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables._g_l_y_f import GlyphCoordinates
from fontTools.varLib.instancer import instantiateVariableFont

FAMILY = "Gray Sans"
WEIGHTS = {"Regular": 400, "Medium": 500, "SemiBold": 600, "Bold": 700}
SQUARENESS = 1.13
OPTICAL_SIZE = 20
ALTERNATES = ["cv05", "cv06", "cv10", "ss01", "ss03", "ss08"]
FEATURES = ["calt", "case", "ccmp", "frac", "kern", "locl", "mark", "mkmk", "tnum", "zero"]
RANGES = [(0x20, 0x24F), (0x2B0, 0x3FF), (0x400, 0x52F), (0x1E00, 0x1EFF), (0x2000, 0x22FF), (0x2300, 0x232F), (0x25A0, 0x25FF)]


def angle(a, b):
    cos = (a[0] * b[0] + a[1] * b[1]) / (math.hypot(*a) * math.hypot(*b))
    return math.degrees(math.acos(max(-1, min(1, cos))))


def square(points, scale):
    start, end, count = points[0], points[-1], len(points) - 2
    first = [points[1][i] - start[i] for i in (0, 1)]
    last = [points[-2][i] - end[i] for i in (0, 1)]
    if count < 2 or not any(first) or not any(last) or not 70 <= angle(first, last) <= 110:
        return points
    grow = scale * 2 * count / 3
    cubic = [start, tuple(start[i] + first[i] * grow for i in (0, 1)), tuple(end[i] + last[i] * grow for i in (0, 1)), end]
    for tolerance in (1, 2, 4, 8, 16, 32):
        spline = curve_to_quadratic(cubic, tolerance)
        if len(spline) <= len(points):
            return spline
    return points


def redraw(glyph, table):
    coordinates, ends, flags = glyph.getCoordinates(table)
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
                    spline = square(run, SQUARENESS)
                    drawn += spline[:-1]
                    drawn_flags += [1] + [0] * (len(spline) - 2)
                    run = [point]
        drawn_ends.append(len(drawn) - 1)
    glyph.coordinates = GlyphCoordinates([(round(x), round(y)) for x, y in drawn])
    glyph.flags = bytearray(drawn_flags)
    glyph.endPtsOfContours = drawn_ends


def swap(font):
    table, chosen = font["GSUB"].table, {}
    for tag in ALTERNATES:
        for record in table.FeatureList.FeatureRecord:
            if record.FeatureTag == tag:
                for index in record.Feature.LookupListIndex:
                    for part in table.LookupList.Lookup[index].SubTable:
                        chosen.update(getattr(getattr(part, "ExtSubTable", part), "mapping", {}))
    for part in font["cmap"].tables:
        if hasattr(part, "cmap"):
            part.cmap = {code: chosen.get(name, name) for code, name in part.cmap.items()}


def rename(font, style, weight):
    names = font["name"]
    notice, licence, link = (names.getDebugName(i) for i in (0, 13, 14))
    names.names = []
    plain = style in ("Regular", "Bold")
    values = {
        0: f"{notice}. Redrawn as {FAMILY} by the gray project.",
        1: FAMILY if plain else f"{FAMILY} {style}",
        2: style if plain else "Regular",
        3: f"1.000;GRAY;GraySans-{style}",
        4: f"{FAMILY} {style}",
        5: "Version 1.000",
        6: f"GraySans-{style}",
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
    font["OS/2"].fsSelection = font["OS/2"].fsSelection & ~0x61 | {"Regular": 0x40, "Bold": 0x20}.get(style, 0)
    font["head"].macStyle = 1 if style == "Bold" else 0
    font["head"].fontRevision = 1.0


source, target = Path(sys.argv[1]), Path(sys.argv[2])
for style, weight in WEIGHTS.items():
    font = instantiateVariableFont(TTFont(source), {"wght": weight, "opsz": OPTICAL_SIZE})
    font.flavor = None
    swap(font)
    options = Options()
    options.layout_features = FEATURES
    options.name_IDs = ["*"]
    subsetter = Subsetter(options)
    subsetter.populate(unicodes=[code for low, high in RANGES for code in range(low, high + 1)])
    subsetter.subset(font)
    glyphs = font["glyf"]
    for name in font.getGlyphOrder():
        glyph = glyphs[name]
        if glyph.numberOfContours > 0:
            redraw(glyph, glyphs)
            glyph.recalcBounds(glyphs)
    if "STAT" in font:
        del font["STAT"]
    rename(font, style, weight)
    font.save(target / f"GraySans-{style}.ttf")
