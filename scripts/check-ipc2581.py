#!/usr/bin/env python3
"""Checks IPC-2581 files written by CircuitCraft from the outside.

    check-ipc2581.py --xsd IPC-2581C.xsd board.xml [--gerber board.zip]

1. The file is valid against the official revision C schema, its keys and
   references included.
2. With the fabrication ZIP of the same board (`pcb.export_fab`), every
   layer holds the same image: both are drawn, the Gerber side by pygerber,
   and compared pixel by pixel.
3. Every package pin, put on the board by its component's transform (turn,
   mirror, move), falls on a pad of the same pin.

Needs lxml; with --gerber also pygerber, numpy and pillow. The schema is the
IPC's and is not kept in this repository.
"""

import argparse
import io
import math
import re
import sys
import zipfile

from lxml import etree

NS = "{http://webstds.ipc.org/2581}"
DPMM = 40
PAIRS = {
    "copper_top.gbr": "TOP",
    "copper_bottom.gbr": "BOTTOM",
    "soldermask_top.gbr": "TOP_SOLDERMASK",
    "soldermask_bottom.gbr": "BOTTOM_SOLDERMASK",
    "silkscreen_top.gbr": "TOP_SILKSCREEN",
    "silkscreen_bottom.gbr": "BOTTOM_SILKSCREEN",
}


def num(e, k):
    return float(e.get(k))


def check_pins(root):
    step = root.find(f".//{NS}Step")
    packages = {p.get("name"): p for p in step.findall(NS + "Package")}
    pads = {}
    for layer in step.findall(NS + "LayerFeature"):
        for pad in layer.iter(NS + "Pad"):
            ref, at = pad.find(NS + "PinRef"), pad.find(NS + "Location")
            if ref is not None:
                key = (layer.get("layerRef"), ref.get("componentRef"), ref.get("pin"))
                pads.setdefault(key, []).append((num(at, "x"), num(at, "y")))
    count, bad = 0, []
    for c in step.findall(NS + "Component"):
        form, at = c.find(NS + "Xform"), c.find(NS + "Location")
        turn = math.radians(float(form.get("rotation", 0))) if form is not None else 0
        mirror = form is not None and form.get("mirror") == "true"
        for pin in packages[c.get("packageRef")].findall(NS + "Pin"):
            p = pin.find(NS + "Location")
            x, y = num(p, "x"), num(p, "y")
            x, y = (
                x * math.cos(turn) - y * math.sin(turn),
                x * math.sin(turn) + y * math.cos(turn),
            )
            x = (-x if mirror else x) + num(at, "x")
            y += num(at, "y")
            found = pads.get((c.get("layerRef"), c.get("refDes"), pin.get("number")), [])
            count += 1
            if not any(math.hypot(x - u, y - v) < 1e-6 for u, v in found):
                bad.append(f"{c.get('refDes')}.{pin.get('number')}")
    return count, bad


class Canvas:
    """A layer drawn at a fixed scale, pixel centres as sample points."""

    def __init__(self, box):
        import numpy as np

        self.np = np
        self.x0, self.y0, x1, y1 = box
        self.w = round((x1 - self.x0) * DPMM)
        self.h = round((y1 - self.y0) * DPMM)
        self.a = np.zeros((self.h, self.w), bool)

    def window(self, x0, y0, x1, y1):
        np = self.np
        i0 = max(0, int((x0 - self.x0) * DPMM) - 1)
        i1 = min(self.w, int((x1 - self.x0) * DPMM) + 2)
        j0 = max(0, int((y0 - self.y0) * DPMM) - 1)
        j1 = min(self.h, int((y1 - self.y0) * DPMM) + 2)
        xs = self.x0 + (np.arange(i0, max(i0, i1)) + 0.5) / DPMM
        ys = self.y0 + (np.arange(j0, max(j0, j1)) + 0.5) / DPMM
        return slice(j0, max(j0, j1)), slice(i0, max(i0, i1)), xs[None, :], ys[:, None]

    def capsule(self, a, b, r):
        np = self.np
        (ax, ay), (bx, by) = a, b
        j, i, x, y = self.window(
            min(ax, bx) - r, min(ay, by) - r, max(ax, bx) + r, max(ay, by) + r
        )
        dx, dy = bx - ax, by - ay
        n = dx * dx + dy * dy
        t = np.clip(((x - ax) * dx + (y - ay) * dy) / n, 0, 1) if n else 0
        self.a[j, i] |= (x - ax - t * dx) ** 2 + (y - ay - t * dy) ** 2 <= r * r

    def shape(self, prim, cx, cy):
        kind = prim.tag.replace(NS, "")
        if kind == "Circle":
            self.capsule((cx, cy), (cx, cy), num(prim, "diameter") / 2)
            return
        w, h = num(prim, "width"), num(prim, "height")
        if kind == "Oval":
            r = min(w, h) / 2
            u, v = w / 2 - r, h / 2 - r
            self.capsule((cx - u, cy - v), (cx + u, cy + v), r)
            return
        assert kind == "RectCenter", kind
        j, i, x, y = self.window(cx - w / 2, cy - h / 2, cx + w / 2, cy + h / 2)
        self.a[j, i] |= (abs(x - cx) <= w / 2) & (abs(y - cy) <= h / 2)

    def region(self, contours):
        """Even-odd fill: an outline and its cutouts, row by row."""
        np = self.np
        ends = [
            np.array([p, q])
            for c in contours
            for p, q in zip(c, c[1:])
            if p[1] != q[1]
        ]
        if not ends:
            return
        e = np.array(ends)
        lo, hi = e[:, :, 1].min(1), e[:, :, 1].max(1)
        for j in range(self.h):
            y = self.y0 + (j + 0.5) / DPMM
            s = e[(lo <= y) & (y < hi)]
            if not len(s):
                continue
            t = (y - s[:, 0, 1]) / (s[:, 1, 1] - s[:, 0, 1])
            xs = np.sort(s[:, 0, 0] + t * (s[:, 1, 0] - s[:, 0, 0]))
            k = np.clip(np.ceil((xs - self.x0) * DPMM - 0.5), 0, self.w).astype(int)
            for a, b in zip(k[::2], k[1::2]):
                self.a[j, a:b] = True


def points(e):
    """The vertices of a contour or polyline; half turns as short lines."""
    out = []
    for s in e:
        kind = s.tag.replace(NS, "")
        if kind in ("PolyBegin", "PolyStepSegment"):
            out.append((num(s, "x"), num(s, "y")))
        elif kind == "PolyStepCurve":
            cx, cy = num(s, "centerX"), num(s, "centerY")
            (ax, ay), (bx, by) = out[-1], (num(s, "x"), num(s, "y"))
            r, a = math.hypot(ax - cx, ay - cy), math.atan2(ay - cy, ax - cx)
            sweep = (math.atan2(by - cy, bx - cx) - a) % math.tau
            assert s.get("clockwise") == "false"
            for k in range(1, 65):
                f = a + sweep * k / 64
                out.append((cx + r * math.cos(f), cy + r * math.sin(f)))
    return out


def draw(root, layer, box):
    shapes = {e.get("id"): e[0] for e in root.iter(NS + "EntryStandard")}
    widths = {e.get("id"): num(e[0], "lineWidth") for e in root.iter(NS + "EntryLineDesc")}
    c = Canvas(box)
    for f in root.iter(NS + "LayerFeature"):
        if f.get("layerRef") != layer:
            continue
        for pad in f.iter(NS + "Pad"):
            at = pad.find(NS + "Location")
            prim = shapes[pad.find(NS + "StandardPrimitiveRef").get("id")]
            c.shape(prim, num(at, "x"), num(at, "y"))
        for line in f.iter(NS + "Polyline"):
            w = widths[line.find(NS + "LineDescRef").get("id")]
            pts = points(line)
            for a, b in zip(pts, pts[1:]):
                c.capsule(a, b, w / 2)
        for contour in f.iter(NS + "Contour"):
            c.region([points(p) for p in contour])
    return c


def gerber_image(parsed, box):
    """A parsed Gerber layer on the same pixel grid, drawn by pygerber."""
    import numpy as np
    from PIL import Image
    from pygerber.gerberx3.api.v2 import ColorScheme, ImageFormatEnum, PixelFormatEnum

    info = parsed.get_info()
    raw = io.BytesIO()
    parsed.render_raster(
        raw,
        dpmm=DPMM,
        color_scheme=ColorScheme.DEFAULT_GRAYSCALE,
        image_format=ImageFormatEnum.PNG,
        pixel_format=PixelFormatEnum.RGBA,
    )
    img = np.asarray(Image.open(io.BytesIO(raw.getvalue())).convert("L")) > 127
    img = img[::-1]
    out = np.zeros((round((box[3] - box[1]) * DPMM), round((box[2] - box[0]) * DPMM)), bool)
    i = round((float(info.min_x_mm) - box[0]) * DPMM)
    j = round((float(info.min_y_mm) - box[1]) * DPMM)
    h, w = min(img.shape[0], out.shape[0] - j), min(img.shape[1], out.shape[1] - i)
    out[j : j + h, i : i + w] = img[:h, :w]
    return out


def thick(diff):
    """Pixels of a difference more than a rounding edge: 3x3 blocks."""
    d = diff[1:-1, 1:-1].copy()
    h, w = diff.shape
    for a in (0, 1, 2):
        for b in (0, 1, 2):
            d &= diff[a : h - 2 + a, b : w - 2 + b]
    return int(d.sum())


def difference(ours, theirs):
    """Pixels that differ; pygerber places its image to the nearest pixel,
    so the best of the nine neighbouring positions counts."""
    import numpy as np

    shifts = sorted(((a, b) for a in (0, 1, -1) for b in (0, 1, -1)), key=lambda s: s[0] ** 2 + s[1] ** 2)
    best = None
    for s in shifts:
        off = thick(ours ^ np.roll(theirs, s, (0, 1)))
        best = off if best is None else min(best, off)
        if best == 0:
            break
    return best


def compare(root, archive):
    from pygerber.gerberx3.api.v2 import GerberFile

    z = zipfile.ZipFile(archive)
    parsed = {}
    for name in PAIRS:
        text = z.read(name).decode()
        if re.search(r"D0[13]\*", text):
            parsed[name] = GerberFile.from_str(text).parse()
    # Whole millimetres around the board and everything drawn beside it.
    xs, ys = zip(*points(root.find(f".//{NS}Profile/{NS}Polygon")))
    corners = [(min(xs), min(ys)), (max(xs), max(ys))]
    for info in (g.get_info() for g in parsed.values()):
        corners.append((float(info.min_x_mm), float(info.min_y_mm)))
        corners.append((float(info.max_x_mm), float(info.max_y_mm)))
    xs, ys = zip(*corners)
    box = (
        math.floor(min(xs)) - 2,
        math.floor(min(ys)) - 2,
        math.ceil(max(xs)) + 2,
        math.ceil(max(ys)) + 2,
    )
    problems, drawn = [], []
    for name, layer in PAIRS.items():
        ours = draw(root, layer, box).a
        if name not in parsed:
            if ours.any():
                problems.append(f"{layer}: not empty, but {name} is")
            continue
        theirs = gerber_image(parsed[name], box)
        off = difference(ours, theirs)
        drawn.append(f"{layer} {int(ours.sum())} px, {off} off")
        if off or not ours.any():
            problems.append(f"{layer}: {off} pixels differ from {name}")
    tools, holes, tool = {}, [], None
    for line in z.read("drill_plated.drl").decode().splitlines():
        if t := re.fullmatch(r"(T\d+)C([\d.]+)", line):
            tools[t[1]] = float(t[2])
        elif re.fullmatch(r"T\d+", line):
            tool = tools[line]
        elif t := re.fullmatch(r"X(-?[\d.]+)Y(-?[\d.]+)", line):
            holes.append((float(t[1]), float(t[2]), tool))
    ours = [(num(h, "x"), num(h, "y"), num(h, "diameter")) for h in root.iter(NS + "Hole")]
    key = lambda h: tuple(round(v * 1000) for v in h)
    if len(ours) != len(holes) or any(
        abs(a - b) > 1 for p, q in zip(sorted(map(key, ours)), sorted(map(key, holes))) for a, b in zip(p, q)
    ):
        problems.append("the holes differ from drill_plated.drl")
    drawn.append(f"{len(ours)} holes")
    return drawn, problems


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("xml")
    ap.add_argument("--xsd", required=True)
    ap.add_argument("--gerber")
    args = ap.parse_args()
    parser = etree.XMLParser(resolve_entities=False, no_network=True, huge_tree=True)
    schema = etree.XMLSchema(etree.parse(args.xsd, parser))
    tree = etree.parse(args.xml, parser)
    if not schema.validate(tree):
        print(f"{args.xml}: FAILED (not valid against the schema)")
        for e in schema.error_log[:20]:
            print(f"  {e}")
        return 1
    problems = []
    count, bad = check_pins(tree.getroot())
    problems += [f"pin {b} is not where its component puts it" for b in bad]
    notes = [f"{count} pins"]
    if args.gerber:
        drawn, more = compare(tree.getroot(), args.gerber)
        notes += drawn
        problems += more
    print(f"{args.xml}: {'FAILED' if problems else 'ok'} ({'; '.join(notes)})")
    for p in problems:
        print(f"  {p}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
