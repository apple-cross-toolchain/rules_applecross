"""pick_p3.py SEED OUT: as pick.py, for the way back: an SVG's Display P3 colours, drawn flat, which the renderer turns to sRGB.

Writes icons whose one layer is an SVG of 36 squares, and to standard output one line per colour with what the renderer is to give: the
colour as Any draws it, in 255ths, before the dither to 8 bits. More than half are picked where the rule and one of pick.py's rivals
disagree, some beside the end of the curve's straight part, two are the ends, the others random.
"""
import json, os, re, sys

import numpy as np

from pick import A, B, CURVES, DATA, END, M2, RIVALS, dot, f, h, look

TOP, TOS = (
    np.array([[int(v) for v in re.findall(r"\d+", row)] for row in re.search(r"const " + n + r": [^=]*= \[(.*?)\];", DATA)[1].split("], [")], np.uint16).view(np.float16).astype(float)
    for n in ("TOP_H", "TOS_H")
)


def half_dot(row, v):
    x = h(row[1] * v[..., 1])
    x = h(row[0] * v[..., 0] + x)
    return h(row[2] * v[..., 2] + x)


def light(colours, curve="rule"):
    """The linear sRGB of colours given in ten thousandths."""
    v = f(CURVES[curve][0](np.asarray(colours) / 10000))
    order = (1, 0, 2) if curve in ("double", "inverse", "whole") else (0, 1, 2)
    return np.stack([dot(row, v, order) for row in M2], -1)


def srgb(colours, curve="rule"):
    y = light(colours, curve)
    return f(np.copysign(CURVES[curve][1](np.abs(y)), y))


def drawn(colours, curve="rule"):
    v = look(B, srgb(colours, curve))
    v = np.stack([np.clip(half_dot(row, v), 0, 1) for row in TOP], -1)
    return 255 * np.stack([np.clip(look(A, half_dot(row, v)), 0, 1) for row in TOS], -1)


def main():
    seed, out = int(sys.argv[1]), sys.argv[2]
    rng = np.random.default_rng(seed)

    def colours(n):
        v = rng.random((n, 3))
        return np.round(np.where(rng.random((n, 3)) < 0.5, v, v**3) * 10000).astype(int)

    found = {rival: [] for rival in RIVALS}
    for _ in range(100):
        lacking = [rival for rival in RIVALS if len(found[rival]) < 12]
        if not lacking:
            break
        c = colours(100000)
        ours, taken = drawn(c), np.zeros(len(c), bool)
        for rival in sorted(lacking, key=lambda rival: len(found[rival])):
            where = np.nonzero((np.abs(drawn(c, rival) - ours) > 0.2).any(1) & ~taken)[0][: 12 - len(found[rival])]
            taken[where] = True
            found[rival] += [tuple(map(int, c[i])) for i in where]
    print({rival: len(v) for rival, v in found.items()}, file=sys.stderr)
    picked = [("disputed: " + rival, v[i]) for i in range(12) for rival, v in found.items() if i < len(v)]
    c = colours(20000)
    off = np.abs(light(c)) / END - 1
    for side, near in (("below", (off < 0) & (off > -0.06)), ("above", (off > 0) & (off < 0.06))):
        picked += [("dark: " + side, tuple(map(int, c[i]))) for i in np.nonzero(near.any(1))[0][:8]]
    picked += [("end", (0, 0, 0)), ("end", (10000, 10000, 10000))]
    picked += [("random", tuple(map(int, v))) for v in colours(180 - len(picked))]
    print("icon\tplace\tpicked\tcolour\tdrawn")
    for n in range(0, len(picked), 36):
        icon = f"P{seed}x{n // 36}"
        folder = os.path.join(out, icon, "Icon.icon")
        os.makedirs(folder + "/Assets")
        shapes = ""
        for i, (why, c) in enumerate(picked[n : n + 36]):
            text = "%.4f %.4f %.4f" % tuple(v / 10000 for v in c)
            print(icon, i, why, "display-p3 " + text, ",".join("%.2f" % v for v in drawn(c)), sep="\t")
            shapes += f'<rect x="{72 + i % 6 * 146}" y="{72 + i // 6 * 146}" width="134" height="134" fill="color(display-p3 {text})"/>'
        with open(folder + "/Assets/l0.svg", "w") as svg:
            svg.write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">' + shapes + "</svg>")
        group = {"layers": [{"image-name": "l0.svg", "name": "l0", "glass": False}], "name": "G0", "shadow": {"kind": "none", "opacity": 0.5}, "translucency": {"enabled": False, "value": 0}, "specular": False}
        with open(folder + "/icon.json", "w") as document:
            json.dump({"fill": {"solid": "srgb:0.50000,0.50000,0.50000,1.00000"}, "groups": [group], "supported-platforms": {"circles": ["watchOS"], "squares": "shared"}}, document, indent=1)


if __name__ == "__main__":
    main()
