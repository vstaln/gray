import unicodedata
from pathlib import Path
import pathops
from fontTools.misc.transform import Transform
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path
from fontTools.ttLib import TTFont

HERE = Path(__file__).parent
WEIGHTS = {"Regular": (400, 0), "Medium": (500, 22), "SemiBold": (600, 46), "Bold": (700, 70)}
FILL = {
    "Sans": {w: f"Inter-{w}.ttf" for w in WEIGHTS},
    "Serif": {w: f"drawn/fill/GraySerif-{w}.ttf" for w in WEIGHTS},
    "Mono": {"Regular": "CommitMono-400.ttf", "Bold": "CommitMono-700.ttf"},
}
TIGHT, ROOM, ROOMY = 120, 24, 12
AT_RING = "M64.5 50A14.5 14.5 0 1 1 35.5 50A14.5 14.5 0 1 1 64.5 50Z"
AT_FRAME = (
    "M64.5 33V57.5A7 7 0 0 0 71.5 64.5L78.69 64.5A12 12 0 0 0 89.08 58.5L90.51 56.02"
    "A12 12 0 0 0 90.51 43.98L75.47 17.99A12 12 0 0 0 65.08 12L34.92 12A12 12 0 0 0 24.53 17.99"
    "L9.48 43.99A12 12 0 0 0 9.48 56.01L24.53 82.01A12 12 0 0 0 34.92 88H74"
)
AT_SIZE, AT_LINE, AT_SIDE = 0.01368, 0.85, 0.07


def space(font):
    table, metrics = font["glyf"], font["hmtx"]
    for code, name in font.getBestCmap().items():
        glyph = table[name]
        if unicodedata.category(chr(code))[0] != "L" or not glyph.numberOfContours:
            continue
        glyph.recalcBounds(table)
        advance = metrics[name][0]
        left, right = (ROOM if side < TIGHT else ROOMY for side in (glyph.xMin, advance - glyph.xMax))
        glyph.coordinates.translate((left, 0))
        glyph.recalcBounds(table)
        metrics[name] = (advance + left + right, glyph.xMin)


def outline(path, transform):
    pen = TTGlyphPen(None)
    path.draw(TransformPen(Cu2QuPen(pen, 0.6), transform))
    return pen.glyph()


def thicken(font, grow, mono):
    glyphs, order = font.getGlyphSet(), font.getGlyphOrder()
    height = font["OS/2"].sxHeight
    made = {}
    for name in order:
        path = pathops.Path()
        glyphs[name].draw(path.getPen(glyphSet=glyphs))
        advance = font["hmtx"][name][0]
        if not list(path.segments):
            made[name] = (None, advance)
            continue
        edge = pathops.Path(path)
        edge.stroke(grow, pathops.LineCap.BUTT_CAP, pathops.LineJoin.MITER_JOIN, 4)
        both = pathops.op(path, edge, pathops.PathOp.UNION)
        both.convertConicsToQuads()
        squeeze = height / (height + grow)
        if mono:
            wide = advance / (advance + grow)
            move = Transform(wide, 0, 0, squeeze, grow / 2 * wide, grow / 2 * squeeze)
        else:
            move = Transform(1, 0, 0, squeeze, grow / 2, grow / 2 * squeeze)
            advance += grow
        made[name] = (outline(both, move), advance)
    for name, (glyph, advance) in made.items():
        if glyph is not None:
            font["glyf"][name] = glyph
        font["hmtx"][name] = (advance, 0)


def at_sign(font):
    glyphs, have = font.getGlyphSet(), font.getBestCmap()
    height = draw(glyphs, have[ord("H")]).bounds[3]
    left, _, right, _ = draw(glyphs, have[ord("I")]).bounds
    scale = height * AT_SIZE
    whole = pathops.Path()
    for shape in (AT_RING, AT_FRAME):
        line = pathops.Path()
        parse_path(shape, line.getPen())
        line.stroke((right - left) * AT_LINE / scale, pathops.LineCap.BUTT_CAP, pathops.LineJoin.ROUND_JOIN, 4)
        whole = pathops.op(whole, line, pathops.PathOp.UNION)
    whole.convertConicsToQuads()
    low, _, high, _ = whole.bounds
    side = height * AT_SIDE
    name = have[ord("@")]
    move = Transform(scale, 0, 0, -scale, side - low * scale, height / 2 + 50 * scale)
    font["glyf"][name] = outline(whole, move)
    font["hmtx"][name] = (round((high - low) * scale + 2 * side), 0)


def draw(glyphs, name):
    path = pathops.Path()
    glyphs[name].draw(path.getPen(glyphSet=glyphs))
    return path


def accented(code, drawn, theirs, glyphs, have, scale, height):
    parts = unicodedata.normalize("NFD", chr(code))
    base = ord(parts[0])
    if len(parts) < 2 or base not in have or base not in theirs:
        return None
    other = draw(glyphs, theirs[base])
    top = max(c.bounds[3] for c in other.contours) if parts[0] not in "ij" else height / scale
    marks = [c for c in draw(glyphs, theirs[code]).contours if c.bounds[1] > top * 0.98 or c.bounds[3] < 20 / scale]
    if not marks:
        return None
    own = draw(drawn, have[base])
    keep = [c for c in own.contours if parts[0] not in "ij" or c.bounds[1] < height * 0.98]
    middle = lambda path: (path.bounds[0] + path.bounds[2]) / 2
    pen = TTGlyphPen(None)
    for contour in keep:
        contour.draw(Cu2QuPen(pen, 0.6))
    shift = middle(own) - middle(other) * scale
    for contour in marks:
        contour.draw(TransformPen(Cu2QuPen(pen, 0.6), Transform(scale, 0, 0, scale, shift, 0)))
    return pen.glyph(), base


def fill(font, source, mono):
    have = font.getBestCmap()
    theirs, glyphs = source.getBestCmap(), source.getGlyphSet()
    advance = font["hmtx"][have[ord("0")]][0]
    scale = font["head"].unitsPerEm / source["head"].unitsPerEm
    if mono:
        scale = advance / source["hmtx"][theirs[ord("0")]][0]
    drawn, height = font.getGlyphSet(), font["OS/2"].sxHeight
    ready = {}
    for code in theirs:
        if code not in have:
            ready[code] = accented(code, drawn, theirs, glyphs, have, scale, height)
    tables = [t for t in font["cmap"].tables if t.isUnicode()]
    for code, name in theirs.items():
        if code in have:
            continue
        new = f"fill.{code:04X}"
        if ready[code]:
            font["glyf"][new], base = ready[code]
            font["hmtx"][new] = font["hmtx"][have[base]]
        else:
            font["glyf"][new] = outline(draw(glyphs, name), Transform(scale, 0, 0, scale, 0, 0))
            font["hmtx"][new] = (advance if mono else round(source["hmtx"][name][0] * scale), 0)
        for table in tables:
            if code < 0x10000 or table.format == 12:
                table.cmap[code] = new


def label(font, family, style, weight):
    full = f"{family} {style}"
    plain = style in ("Regular", "Bold")
    names = font["name"]
    for number in (1, 2, 4, 6, 16, 17):
        names.removeNames(nameID=number)
    values = {
        1: family if plain else full,
        2: style if plain else "Regular",
        4: full,
        6: full.replace(" ", "", 1).replace(" ", "-"),
        16: family,
        17: style,
    }
    for number, value in values.items():
        names.setName(value, number, 3, 1, 0x409)
    font["OS/2"].usWeightClass = weight
    font["OS/2"].fsSelection = 0x80 | (0x20 if style == "Bold" else 0x40)
    font["head"].macStyle = 1 if style == "Bold" else 0


for kind, fills in FILL.items():
    for style, source in fills.items():
        weight, grow = WEIGHTS[style]
        font = TTFont(HERE / "drawn" / f"Gray{kind}-Regular.ttf")
        other = TTFont(HERE / source)
        if kind == "Sans":
            space(font)
        if grow:
            thicken(font, grow, kind == "Mono")
        fill(font, other, kind == "Mono")
        if kind == "Sans":
            at_sign(font)
        if kind == "Serif":
            fill(font, TTFont(HERE / f"Inter-{style}.ttf"), False)
        label(font, f"Gray {kind}", style, weight)
        for name in font.getGlyphOrder():
            glyph = font["glyf"][name]
            glyph.recalcBounds(font["glyf"])
            font["hmtx"][name] = (font["hmtx"][name][0], getattr(glyph, "xMin", 0) or 0)
        for table in ("DSIG", "fpgm", "prep", "cvt "):
            if table in font:
                del font[table]
        font.save(HERE / f"Gray{kind}-{style}.ttf")
        print(kind, style, len(font.getBestCmap()))
