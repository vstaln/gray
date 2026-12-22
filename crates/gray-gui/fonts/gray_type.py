import math
import unicodedata

import pathops
import uharfbuzz as hb
from fontTools import agl
from fontTools.misc.transform import Transform
from fontTools.otlLib.builder import buildLookup, buildSingleSubstSubtable
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.scaleUpem import scale_upem
from fontTools.ttLib.tables import otTables
from fontTools.varLib.instancer import instantiateVariableFont

from shape import Facet, contours, flat, lerp, ray, reshape

EM, ASCENT, DESCENT = 2048, 1984, 494
XHEIGHT, CAPHEIGHT = 1097, 1490
SLOPE = 0.2
WEIGHTS = {"Regular": 400, "Medium": 500, "SemiBold": 600, "Bold": 700}
FEATURES = ["calt", "case", "ccmp", "dnom", "frac", "kern", "locl", "mark", "mkmk", "numr", "ordn", "sinf", "subs", "sups"]
RANGES = [(0x20, 0x24F), (0x250, 0x3FF), (0x400, 0x52F), (0x1E00, 0x1EFF), (0x2000, 0x23FF), (0x25A0, 0x25FF)]
TALL_MARKS = set("!?&#%@/\\|¡¿§¶†‡©®™")
DOTTED = set(".:;!?ij¡¿·…‥․•¨˙‧∙÷ŀĿ")
STOPS = set(".:;…‥!?¡¿")
RINGED = set("@©®℗℮")
COMMAS = set(",;‘’‚‛“”„‟")


def new_path(glyphset=None):
    path = pathops.Path()
    return path, path.getPen(glyphSet=glyphset)


def polygon(*points):
    path, pen = new_path()
    pen.moveTo(points[0])
    for point in points[1:]:
        pen.lineTo(point)
    pen.closePath()
    path.simplify(clockwise=True)
    return path


def join(*paths):
    out = paths[0]
    for path in paths[1:]:
        out = pathops.op(out, path, pathops.PathOp.UNION, fix_winding=True)
    out.simplify(fix_winding=True, keep_starting_points=False, clockwise=True)
    return out


def cut(path, *others):
    for other in others:
        path = pathops.op(path, other, pathops.PathOp.DIFFERENCE, fix_winding=True)
    return path


def overlap(path, other):
    return pathops.op(path, other, pathops.PathOp.INTERSECTION, fix_winding=True)


def moved(path, *transform):
    out, pen = new_path()
    path.draw(TransformPen(pen, Transform(*transform)))
    return out


def subset_path(shapes, keep):
    out, pen = new_path()
    for shape in shapes:
        if keep(shape):
            draw_shape(shape, pen)
    return out


def draw_shape(shape, pen):
    pen.moveTo(shape[0][0])
    for seg in shape:
        if len(seg) == 2:
            pen.lineTo(seg[1])
        else:
            pen.qCurveTo(*seg[1:])
    pen.closePath()


def tidy(path):
    out, pen = new_path()
    for shape in contours(path):
        start = max(range(len(shape)), key=lambda i: math.dist(shape[i][0], shape[i][-1]))
        kept = []
        for seg in shape[start:] + shape[:start]:
            if len(kept) > 1 and math.dist(seg[0], seg[-1]) < 7:
                kept[-1] = (*kept[-1][:-1], seg[-1])
            else:
                kept.append(seg)
        draw_shape(kept, pen)
    return out


def box(shape):
    points = flat(shape)
    xs, ys = [p[0] for p in points], [p[1] for p in points]
    return min(xs), min(ys), max(xs), max(ys)


def area(shape):
    points = flat(shape)
    return -sum(a[0] * b[1] - a[1] * b[0] for a, b in zip(points, points[1:] + points[:1])) / 2


def hexagon(cx, cy, w, h):
    return polygon((cx - w / 2, cy), (cx - w / 4, cy + h / 2), (cx + w / 4, cy + h / 2), (cx + w / 2, cy), (cx + w / 4, cy - h / 2), (cx - w / 4, cy - h / 2))


def is_dot(shape, stem):
    x0, y0, x1, y1 = box(shape)
    w, h = x1 - x0, y1 - y0
    return 0.7 * stem < w < 1.9 * stem and 0.7 < w / h < 1.4 and area(shape) > 0.42 * w * h


def is_comma(shape, stem):
    x0, y0, x1, y1 = box(shape)
    return y1 - y0 > 1.25 * (x1 - x0) and y1 - y0 < 3.6 * stem and x1 - x0 < 2.2 * stem


def blade(shape, w, flipped):
    x0, y0, x1, y1 = box(shape)
    h = max((y1 - y0) * 1.04, w * 1.9)
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    points = [(w * 0.02, h / 2), (w * 0.72, h / 2), (w * 0.72, h * 0.12), (-w * 0.1, -h / 2), (-w * 0.66, -h / 2), (-w * 0.12, h * 0.02)]
    sign = -1 if flipped else 1
    return polygon(*[(cx + sign * x, cy + sign * y) for x, y in points])


def write_licence(source, target, family, notices):
    body = source.read_text().split("\n", 1)[1]
    changes = f"{family} is a modified version of the fonts named above. It is not made or endorsed by their authors."
    target.write_text("\n".join(notices) + "\n\n" + changes + "\n" + body)


class Builder:
    def __init__(self, source, axes, stem, xscale, facet, capital, point, space, track=0):
        font = TTFont(source)
        location = {axis.axisTag: axis.defaultValue for axis in font["fvar"].axes}
        location.update(axes)
        font = instantiateVariableFont(font, location)
        options = Options()
        options.layout_features = FEATURES
        options.name_IDs = ["*"]
        options.glyph_names = True
        options.notdef_outline = True
        options.hinting = False
        subsetter = Subsetter(options)
        subsetter.populate(unicodes=[c for low, high in RANGES for c in range(low, high + 1)])
        subsetter.subset(font)
        for tag in ("STAT", "BASE", "DSIG", "gasp", "MVAR", "HVAR", "avar", "GDEF_"):
            if tag in font:
                del font[tag]
        scale_upem(font, round(font["head"].unitsPerEm * XHEIGHT / self.height(font, "x")))
        font["head"].unitsPerEm = EM
        font.recalcTimestamp = False
        self.font, self.stem, self.xscale, self.facet, self.capital = font, stem, xscale, facet, capital
        self.point = point * stem
        self.cap = CAPHEIGHT / self.height(font, "H")
        self.cmap = font.getBestCmap()
        self.paths, self.widths, self.redrawn = {}, {}, {}
        glyphset = font.getGlyphSet()
        for name in font.getGlyphOrder():
            path, pen = new_path(glyphset)
            glyphset[name].draw(pen)
            path.simplify(fix_winding=True, keep_starting_points=False, clockwise=True)
            self.paths[name] = moved(path, xscale, 0, 0, self.yscale(name), 0, 0)
            self.widths[name] = round(glyphset[name].width * xscale) + (track if glyphset[name].width else 0)
            if unicodedata.category(self.char(name)[:1] or " ") == "Mn":
                self.widths[name] = 0
        for char in " \u00a0":
            self.widths[self.name(char)] = round(self.widths[self.name(char)] * space)
        self.anchors()

    def height(self, font, letter):
        pen = BoundsPen(font.getGlyphSet())
        font.getGlyphSet()[font.getBestCmap()[ord(letter)]].draw(pen)
        return pen.bounds[3]

    def char(self, name):
        return agl.toUnicode(name.split(".")[0]) or ""

    def tall(self, name):
        char = self.char(name)[:1]
        if not char or name.endswith((".dnom", ".numr", ".sups", ".subs", ".sinf", ".sc")):
            return False
        return unicodedata.category(char) in ("Lu", "Lt", "Nd", "Sc") or char in TALL_MARKS

    def yscale(self, name):
        return self.cap if self.tall(name) else 1

    def anchors(self):
        def fix(anchor, scale):
            if anchor is not None:
                anchor.XCoordinate = round(anchor.XCoordinate * self.xscale)
                anchor.YCoordinate = round(anchor.YCoordinate * scale)

        for lookup in self.font["GPOS"].table.LookupList.Lookup:
            for table in lookup.SubTable:
                table = getattr(table, "ExtSubTable", table)
                if table.LookupType == 4:
                    for name, record in zip(table.BaseCoverage.glyphs, table.BaseArray.BaseRecord):
                        for anchor in record.BaseAnchor:
                            fix(anchor, self.yscale(name))
                    for record in table.MarkArray.MarkRecord:
                        fix(record.MarkAnchor, 1)
                elif table.LookupType == 6:
                    for record in table.Mark1Array.MarkRecord:
                        fix(record.MarkAnchor, 1)
                    for record in table.Mark2Array.Mark2Record:
                        for anchor in record.Mark2Anchor:
                            fix(anchor, 1)

    def name(self, char):
        return self.cmap[ord(char)]

    def shapes(self, char):
        return contours(self.paths[self.name(char)])

    def redraw(self, char, path, width=None):
        name = self.name(char)
        self.paths[name] = path
        grown = round(width) - self.widths[name] if width else 0
        self.widths[name] += grown
        self.redrawn[name] = grown

    def parts(self, name, offset=(0, 0)):
        glyph = self.font["glyf"][name]
        if not glyph.isComposite():
            return [(name, offset)]
        out = []
        for component in glyph.components:
            x, y = getattr(component, "x", 0), getattr(component, "y", 0)
            if hasattr(component, "transform"):
                return []
            out += self.parts(component.glyphName, (offset[0] + x, offset[1] + y))
        return out

    def settle(self):
        for name in self.font.getGlyphOrder():
            if name in self.redrawn or not self.font["glyf"][name].isComposite():
                continue
            parts = self.parts(name)
            if not any(part in self.redrawn for part, _ in parts):
                continue
            self.widths[name] += self.redrawn.get(parts[0][0], 0)
            self.paths[name] = join(*[moved(self.paths[part], 1, 0, 0, 1, x * self.xscale, y) for part, (x, y) in parts])

    def narrow(self, char, scale):
        name = self.name(char)
        self.paths[name] = moved(self.paths[name], scale, 0, 0, 1, 0, 0)
        self.widths[name] = round(self.widths[name] * scale)

    def cut_counters(self):
        for name, path in self.paths.items():
            if name != ".notdef":
                rule = Facet(self.stem, largest=420) if self.char(name) in RINGED else self.capital if self.tall(name) else self.facet
                self.paths[name] = reshape(path, rule)

    def slant_bar(self, char, slope=SLOPE, drop=0.02):
        path = self.paths[self.name(char)]
        shapes = contours(path)
        outline = [flat(s) for s in shapes]
        eye = max((s for s in shapes if area(s) < 0), key=lambda s: box(s)[2])
        silhouette = join(*[subset_path([s], lambda _: True) for s in shapes if area(s) > 0])
        ex0, ey0, ex1, ey1 = box(eye)
        right = max(box(s)[2] for s in shapes)
        xm = (ex0 + ex1) / 2
        middle = (ey0 + ey1) / 2
        top = middle - ray((xm, middle), (0, -1), outline, 1)
        low = top - ray((xm, top - 1), (0, -1), outline, 2) - 1
        left = xm - ray((xm, low - 40), (-1, 0), outline, 1)
        left = min(left, ex0)
        shift = -drop * XHEIGHT

        def line(y, x):
            return x, y + shift + slope * (x - xm)

        far = right + 60
        hollow = polygon((ex0, top + 30), (ex1 - 1, top + 30), (ex1 - 1, low - 2), (ex0, low - 2))
        under = polygon(line(low, xm), line(low, far), (far, low - 6), (xm, low - 6))
        bar = polygon(line(low, left - 20), line(low, far), line(top, far), line(top, left - 20))
        body = cut(path, hollow, under)
        self.redraw(char, join(body, overlap(bar, silhouette)))

    def blade_t(self, char="t", rise=265):
        path = self.paths[self.name(char)]
        shapes = contours(path)
        outline = [flat(s) for s in shapes]
        x0, _, x1, y1 = box(max(shapes, key=area))
        top = y1 - ray((x0 + 12, y1 + 1), (0, -1), outline, 1) + 1
        y = (top + y1) / 2 - 20
        near = x0 - 5 + ray((x0 - 5, y), (1, 0), outline, 1)
        far = near + 2 + ray((near + 2, y), (1, 0), outline, 2)
        body = cut(path, polygon((x0 - 9, top), (x0 - 9, y1 + 99), (x1 + 9, y1 + 99), (x1 + 9, top)))
        self.redraw(char, join(body, polygon((x0, top - 8), (x0, top), (far, min(y1, top + rise)), (far, top - 8))))

    def tail_l(self):
        hook, stem = self.paths[self.name("t")], self.paths[self.name("l")]
        x0, _, x1, y1 = box(self.shapes("l")[0])
        outline = [flat(s) for s in self.shapes("t")]
        y = XHEIGHT * 0.5
        near = -200 + ray((-200, y), (1, 0), outline, 1)
        lower = overlap(hook, polygon((-300, -300), (-300, y), (3000, y), (3000, -300)))
        upper = overlap(stem, polygon((-300, y - 4), (-300, 3000), (3000, 3000), (3000, y - 4)))
        reach = box(max(self.shapes("t"), key=area))[2] - near + x0
        self.redraw("l", join(upper, moved(lower, 1, 0, 0, 1, x0 - near, 0)), reach + x0 * 0.35)

    def figures(self):
        names = [self.name(d) for d in "0123456789"]
        slashed = self.slash(self.paths[names[0]])
        self.add("zero.slash", slashed, self.widths[names[0]])
        mapping = {names[0]: "zero.slash"}
        width = max(self.widths[n] for n in names[:1] + names[2:])
        tabular = {}
        for name in names:
            fit = min(1, width / self.widths[name])
            self.add(name + ".tab", moved(self.paths[name], fit, 0, 0, 1, (width - self.widths[name] * fit) / 2, 0), width)
            tabular[name] = name + ".tab"
        self.add("zero.tab.slash", moved(slashed, 1, 0, 0, 1, (width - self.widths[names[0]]) / 2, 0), width)
        mapping["zero.tab"] = "zero.tab.slash"
        self.feature("tnum", tabular)
        self.feature("zero", mapping)

    def slash(self, path):
        shapes = contours(path)
        silhouette = join(*[subset_path([s], lambda _: True) for s in shapes if area(s) > 0])
        x0, y0, x1, y1 = box(next(s for s in shapes if area(s) < 0))
        w = self.stem * 0.42
        inset = 0.12 * (y1 - y0)
        a, b = (x0 - 10, y0 + inset), (x1 + 10, y1 - inset)
        return join(path, overlap(polygon((a[0], a[1] + w), (b[0], b[1] + w), (b[0], b[1] - w), (a[0], a[1] - w)), silhouette))

    def marks(self):
        for name, path in self.paths.items():
            text = unicodedata.normalize("NFD", self.char(name))
            marked = name.startswith(("dieresis", "dotaccent", "uni0307", "uni0308", "uni0323", "uni0324", "dotbelow")) or any(c in "̣̤̇̈" for c in text)
            dots, commas = marked or any(c in DOTTED for c in text), any(c in COMMAS for c in text)
            if not dots and not commas:
                continue
            flipped = any(c in "‘“" for c in text)
            out, pen = new_path()
            for shape in contours(path):
                x0, y0, x1, y1 = box(shape)
                if dots and is_dot(shape, self.stem if y1 - y0 > self.stem * 0.7 else (y1 - y0)):
                    size = math.sqrt(area(shape) / 0.75)
                    if any(c in STOPS for c in text):
                        size = min(max(size, self.point), self.widths[name] / 3 * 0.8 if text == "…" else 9999)
                        y1 = y0 + size * 0.98 if y0 < XHEIGHT * 0.4 else y1
                    hexagon((x0 + x1) / 2, (y0 + y1) / 2, size * 1.04, size * 0.98).draw(pen)
                elif commas and is_comma(shape, self.stem):
                    blade(shape, self.point * 0.86, flipped).draw(pen)
                else:
                    draw_shape(shape, pen)
            self.paths[name] = out

    def bear(self, chars, left, right):
        for name in {self.name(char) for char in chars}:
            x0, _, x1, _ = self.paths[name].bounds
            self.paths[name] = moved(self.paths[name], 1, 0, 0, 1, left - x0, 0)
            self.widths[name] = round(x1 - x0 + left + right)

    def tighten(self, chars, amount):
        for name in self.paths:
            if "." not in name and unicodedata.normalize("NFD", self.char(name))[:1] in set(chars):
                self.paths[name] = moved(self.paths[name], 1, 0, 0, 1, -amount, 0)
                self.widths[name] -= 2 * amount

    def bullet(self):
        name = self.name("•")
        self.paths[name] = hexagon(self.widths[name] / 2, XHEIGHT * 0.48, 560, 520)

    def lower_accents(self):
        for name, path in self.paths.items():
            if not self.tall(name) or not path.bounds or path.bounds[3] <= ASCENT or len(unicodedata.normalize("NFD", self.char(name))) != 2:
                continue
            shapes = contours(path)
            above = [s for s in shapes if area(s) > 0 and box(s)[1] > CAPHEIGHT + 60]
            above += [s for s in shapes if area(s) < 0 and any(box(o)[1] < box(s)[1] and box(o)[0] < box(s)[0] < box(o)[2] for o in above)]
            if above:
                room = min(box(s)[1] for s in above) - CAPHEIGHT - 60
                drop = min(path.bounds[3] - ASCENT, room)
                out, pen = new_path()
                for shape in shapes:
                    draw_shape([tuple((x, y - drop) for x, y in seg) for seg in shape] if shape in above else shape, pen)
                self.paths[name] = out

    def compile(self):
        font = self.font
        order = [n for n in self.paths]
        font.setGlyphOrder(order)
        glyf = newTable("glyf")
        glyf.glyphs, glyf.glyphOrder = {}, order
        for name in order:
            pen = TTGlyphPen(None)
            path = pathops.Path()
            tidy(self.paths[name]).draw(path.getPen())
            path.convertConicsToQuads()
            path.draw(pen)
            glyph = pen.glyph()
            glyph.coordinates.toInt() if glyph.numberOfContours > 0 else None
            glyf[name] = glyph
            glyph.recalcBounds(glyf)
            font["hmtx"][name] = self.widths[name], getattr(glyph, "xMin", 0) if glyph.numberOfContours else 0
        font["glyf"] = glyf
        font["loca"] = newTable("loca")
        font["maxp"].numGlyphs = len(order)
        for tag in ("cvt ", "fpgm", "prep"):
            if tag in font:
                del font[tag]
        gasp = newTable("gasp")
        gasp.version, gasp.gaspRange = 1, {0xFFFF: 0xF}
        font["gasp"] = gasp

    def encode(self, code, name):
        for table in self.font["cmap"].tables:
            if table.isUnicode() and (code < 0x10000 or table.format == 12):
                table.cmap[code] = name
        self.cmap[code] = name

    def add(self, name, path, width, code=None):
        self.paths[name], self.widths[name] = path, round(width)
        if code is not None:
            self.encode(code, name)

    def feature(self, tag, mapping):
        table = self.font["GSUB"].table
        lookup = buildLookup([buildSingleSubstSubtable(mapping)])
        table.LookupList.Lookup.append(lookup)
        table.LookupList.LookupCount = len(table.LookupList.Lookup)
        record = otTables.FeatureRecord()
        record.FeatureTag = tag
        record.Feature = otTables.Feature()
        record.Feature.FeatureParams = None
        record.Feature.LookupListIndex = [len(table.LookupList.Lookup) - 1]
        record.Feature.LookupCount = 1
        table.FeatureList.FeatureRecord.append(record)
        index = len(table.FeatureList.FeatureRecord) - 1
        table.FeatureList.FeatureCount = index + 1
        for script in table.ScriptList.ScriptRecord:
            systems = [r.LangSys for r in script.Script.LangSysRecord]
            if script.Script.DefaultLangSys:
                systems.append(script.Script.DefaultLangSys)
            for system in systems:
                system.FeatureIndex.append(index)
                system.FeatureCount = len(system.FeatureIndex)

    def compose(self, wanted, scratch):
        self.compile()
        self.font.save(scratch)
        shaper = hb.Font(hb.Face(open(scratch, "rb").read()))
        order = self.font.getGlyphOrder()
        done, known = [], set(self.cmap)
        for code in sorted(wanted - known):
            kind = unicodedata.decomposition(chr(code))
            if not kind or kind.startswith(("<super>", "<sub>", "<font>", "<circle>", "<noBreak>")):
                continue
            text = unicodedata.normalize("NFKD" if kind.startswith("<") else "NFD", chr(code))
            if any(ord(c) not in known for c in text) or not text.strip():
                continue
            buffer = hb.Buffer()
            buffer.add_str(text)
            buffer.guess_segment_properties()
            hb.shape(shaper, buffer, {"frac": True} if kind.startswith("<fraction>") else {})
            x, pieces = 0, []
            for info, pos in zip(buffer.glyph_infos, buffer.glyph_positions):
                pieces.append(moved(self.paths[order[info.codepoint]], 1, 0, 0, 1, x + pos.x_offset, pos.y_offset))
                x += pos.x_advance
            if not kind.startswith("<") and x != self.widths[order[buffer.glyph_infos[0].codepoint]]:
                continue
            self.add(f"uni{code:04X}", join(*pieces), x, code)
            done.append(code)
        return done

    def borrow(self, source, axes, wanted):
        font = TTFont(source)
        location = {a.axisTag: a.defaultValue for a in font["fvar"].axes}
        location.update(axes)
        font = instantiateVariableFont(font, location)
        scale = XHEIGHT / self.height(font, "x")
        cmap, glyphset, done = font.getBestCmap(), font.getGlyphSet(), []
        for code in sorted(wanted - set(self.cmap)):
            if code not in cmap:
                continue
            path, pen = new_path(glyphset)
            glyphset[cmap[code]].draw(pen)
            path.simplify(fix_winding=True, keep_starting_points=False, clockwise=True)
            path = moved(path, scale, 0, 0, scale, 0, 0)
            drawn = unicodedata.category(chr(code)) in ("Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Nd", "Nl", "No")
            if drawn and not unicodedata.decomposition(chr(code)).startswith("<circle>") and chr(code) not in RINGED:
                path = reshape(path, self.facet)
            self.add(f"uni{code:04X}", path, glyphset[cmap[code]].width * scale, code)
            done.append(code)
        return done

    def underline(self, code, base):
        path, width = self.paths[self.name(base)], self.widths[self.name(base)]
        x0, _, x1, _ = path.bounds
        bar = polygon((x0, -DESCENT * 0.62), (x1, -DESCENT * 0.62), (x1, -DESCENT * 0.62 + self.stem * 0.8), (x0, -DESCENT * 0.62 + self.stem * 0.8))
        self.add(f"uni{code:04X}", join(path, bar), width, code)

    def finish(self, family, style, target, notices):
        self.compile()
        font, weight = self.font, WEIGHTS[style]
        line, os2 = font["hhea"], font["OS/2"]
        line.ascent = os2.sTypoAscender = os2.usWinAscent = ASCENT
        line.descent = os2.sTypoDescender = -DESCENT
        os2.usWinDescent = DESCENT
        line.lineGap = os2.sTypoLineGap = 0
        os2.sxHeight, os2.sCapHeight = XHEIGHT, CAPHEIGHT
        names, compact = font["name"], family.replace(" ", "")
        licence, link = names.getDebugName(13), names.getDebugName(14)
        names.names = []
        plain = style in ("Regular", "Bold")
        values = {
            0: " ".join(notices) + f" Redrawn as {family} by the gray project.",
            1: family if plain else f"{family} {style}",
            2: style if plain else "Regular",
            3: f"2.000;GRAY;{compact}-{style}",
            4: f"{family} {style}",
            5: "Version 2.000",
            6: f"{compact}-{style}",
            13: licence,
            14: link,
        }
        if not plain:
            values.update({16: family, 17: style})
        for number, value in values.items():
            names.setName(value, number, 3, 1, 0x409)
        os2.usWeightClass = weight
        os2.achVendID = "GRAY"
        os2.fsType = 0
        os2.fsSelection = {"Regular": 0x40, "Bold": 0x20}.get(style, 0) | 0x80
        os2.version = max(os2.version, 4)
        font["head"].macStyle = 1 if style == "Bold" else 0
        font["head"].fontRevision = 2.0
        os2.recalcUnicodeRanges(font)
        os2.recalcAvgCharWidth(font)
        font.save(target)
