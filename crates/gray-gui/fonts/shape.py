import math

import pathops


def split_quad(p0, p1, p2):
    cuts = []
    for i in (0, 1):
        d = p0[i] - 2 * p1[i] + p2[i]
        if abs(d) > 1e-6:
            t = (p0[i] - p1[i]) / d
            if 0.02 < t < 0.98:
                cuts.append(t)
    pieces, last = [], 0.0
    for t in sorted(cuts):
        s = (t - last) / (1 - last)
        a = tuple(p0[i] + (p1[i] - p0[i]) * s for i in (0, 1))
        b = tuple(p1[i] + (p2[i] - p1[i]) * s for i in (0, 1))
        m = tuple(a[i] + (b[i] - a[i]) * s for i in (0, 1))
        pieces.append((p0, a, m))
        p0, p1, last = m, b, t
    return pieces + [(p0, p1, p2)]


def contours(path):
    out, current, start = [], [], None
    for verb, pts in path.segments:
        if verb == "moveTo":
            current, start = [], pts[0]
            here = start
        elif verb == "lineTo":
            if pts[0] != here:
                current.append((here, pts[0]))
            here = pts[0]
        elif verb == "qCurveTo":
            offs = list(pts[:-1])
            end = pts[-1]
            if end is None:
                current = []
                start = here = end = lerp(offs[-1], offs[0], 0.5)
            for i, off in enumerate(offs):
                nxt = end if i == len(offs) - 1 else tuple((off[k] + offs[i + 1][k]) / 2 for k in (0, 1))
                current += split_quad(here, off, nxt)
                here = nxt
        elif verb in ("closePath", "endPath"):
            if here != start:
                current.append((here, start))
            if current:
                out.append(current)
    return out


def direction(a, b):
    d = math.hypot(b[0] - a[0], b[1] - a[1]) or 1
    return (b[0] - a[0]) / d, (b[1] - a[1]) / d


def ends(seg):
    a, b = seg[0], seg[-1]
    if len(seg) == 2:
        return direction(a, b), direction(a, b)
    m = seg[1]
    return direction(a, m if m != a else b), direction(m if m != b else a, b)


def turn(u, v):
    return math.degrees(math.atan2(u[0] * v[1] - u[1] * v[0], u[0] * v[0] + u[1] * v[1]))


def octant(seg):
    a, b = seg[0], seg[-1]
    return (b[0] >= a[0]), (b[1] >= a[1])


def runs(contour):
    items = []
    for seg in contour:
        u, v = ends(seg)
        t = turn(u, v) if len(seg) == 3 else 0
        if items and len(seg) == 3 and items[-1]["kind"] == "curve":
            last = items[-1]
            smooth = abs(turn(last["v"], u)) < 8
            if smooth and last["sign"] == (t > 0) and last["oct"] == octant(seg) and abs(last["turn"] + t) < 100:
                last["segs"].append(seg)
                last["v"] = v
                last["turn"] += t
                continue
        if len(seg) == 3 and abs(t) > 1.0:
            items.append(dict(kind="curve", segs=[seg], u=u, v=v, turn=t, sign=t > 0, oct=octant(seg)))
        else:
            items.append(dict(kind="line", segs=[(seg[0], seg[-1])], u=direction(seg[0], seg[-1]), v=direction(seg[0], seg[-1])))
    if len(items) > 1 and items[0]["kind"] == items[-1]["kind"] == "curve":
        a, b = items[-1], items[0]
        if abs(turn(a["v"], b["u"])) < 8 and a["sign"] == b["sign"] and a["oct"] == b["oct"] and abs(a["turn"] + b["turn"]) < 100:
            a["segs"] += b["segs"]
            a["v"] = b["v"]
            a["turn"] += b["turn"]
            items.pop(0)
    return items


def corner(p0, u, p1, v):
    d = u[0] * v[1] - u[1] * v[0]
    if abs(d) < 0.15:
        return None
    w = p1[0] - p0[0], p1[1] - p0[1]
    s = (w[0] * v[1] - w[1] * v[0]) / d
    if s <= 0:
        return None
    return p0[0] + u[0] * s, p0[1] + u[1] * s


def lerp(a, b, t):
    return a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t


def reshape(path, rule):
    shapes = contours(path)
    outline = [flat(c) for c in shapes]
    out = pathops.Path()
    pen = out.getPen()
    for contour in shapes:
        cmds = []
        for item in runs(contour):
            p0, p1 = item["segs"][0][0], item["segs"][-1][-1]
            new = rule(item, p0, p1, outline) if item["kind"] == "curve" else None
            if new is None:
                new = [("l", seg[1]) if len(seg) == 2 else ("q", seg[1], seg[2]) for seg in item["segs"]]
            cmds += new
        pen.moveTo(cmds[-1][-1])
        for command in cmds:
            if command[0] == "l":
                pen.lineTo(command[1])
            else:
                pen.qCurveTo(*command[1:])
        pen.closePath()
    return out


def flat(contour, steps=8):
    points = []
    for seg in contour:
        if len(seg) == 2:
            points.append(seg[0])
        else:
            a, c, b = seg
            for i in range(steps):
                t = i / steps
                points.append(lerp(lerp(a, c, t), lerp(c, b, t), t))
    return points


def ray(origin, d, outline, skip):
    best = None
    for points in outline:
        for i, a in enumerate(points):
            b = points[(i + 1) % len(points)]
            e = b[0] - a[0], b[1] - a[1]
            det = d[0] * e[1] - d[1] * e[0]
            if abs(det) < 1e-9:
                continue
            w = a[0] - origin[0], a[1] - origin[1]
            t = (w[0] * e[1] - w[1] * e[0]) / det
            s = (w[0] * d[1] - w[1] * d[0]) / det
            if t > skip and -1e-6 <= s <= 1 + 1e-6 and (best is None or t < best):
                best = t
    return best


class Facet:
    def __init__(self, stem, cut=0.12, keep=0.7, thin=0.7, thick=1.25, swell=1.45, smallest=90, largest=9999):
        self.stem, self.cut, self.keep, self.swell = stem, cut, keep, swell
        self.thin, self.thick, self.smallest = thin * stem, thick * stem, smallest
        self.largest = largest

    def __call__(self, item, p0, p1, outline):
        if not item["sign"]:
            return None
        w, h = p1[0] - p0[0], p1[1] - p0[1]
        if not self.smallest <= math.hypot(w, h) <= self.largest:
            return None
        if abs(item["turn"]) < 14:
            return [("l", p1)]
        t = corner(p0, item["u"], p1, item["v"])
        if t is None:
            return None
        d = direction(lerp(p0, p1, 0.5), t)

        def weight(k):
            return ray(lerp(lerp(p0, t, k), lerp(p1, t, k), 0.5), d, outline, 1.0)

        plain = weight(0.55) or 1e9
        if (w > 0) == (h > 0):
            k, floor = self.keep, min(self.thin, 0.86 * plain)
            while k > 0.15 and (weight(k) or 1e9) < floor:
                k -= 0.03
        else:
            k, ceiling = self.cut, min(self.thick, self.swell * plain)
            while k < 0.62 and (weight(k) or 0) > ceiling:
                k += 0.03
        return [("l", lerp(p0, t, k)), ("l", lerp(p1, t, k)), ("l", p1)]
