"""pick.py SEED OUT: an untouched set for the rule by which a document's colour is drawn (icon-renderer.md, "Colours beside a step").

Writes icons of flat fills to OUT, for Xcode to compile, and to standard output one line per colour with what the renderer is to give:
the fill's stop in 255ths before the dither, and Tintable's grey in 255ths. Half the colours are random; the others are picked where the
candidate curves disagree, more of them about the grey than about the fill:

- whole: the profiles' curve inverted with its numbers whole (a grey's rule)
- exponent: the same with 1/g in 65536ths
- inverse: (r(a^-g) y)^(1/g) - r(b/a), r to 65536ths (a fill's rule)

The curves, the matrices and the steps repeat src/glass.rs, whose filter tables (glass_data.rs) are read. Needs numpy.
"""
import json, os, random, re, sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = open(os.path.join(HERE, "../../../tools/apple_tools/crates/actool/src/glass_data.rs")).read()


def table(name):
    body = re.search(r"const " + name + r": \[u16; 4096\] = \[(.*?)\];", DATA, re.S)[1]
    return [int(v, 0) for v in re.findall(r"0x[0-9a-f]+|\d+", body)]


def h(v):
    return float(np.float16(v))


def f(v):
    return float(np.float32(v))


def r16(v):
    return round(v * 65536) / 65536


def look(t, v):
    bits = int(np.float16(v).view(np.uint16))
    value = float(np.uint16(t[(bits & 0x7FFF) >> 3]).view(np.float16))
    return -value if bits & 0x8000 else value


A, B = table("FILTER_A"), table("FILTER_B")
M1, M2 = (
    [[f(v) for v in re.findall(r"-?\d+\.\d+(?:e-?\d+)?", row)] for row in re.search(r"const " + n + r": [^=]*= \[(.*?)\];", DATA)[1].split("], [")]
    for n in ("M1", "M2")
)
G, SLOPE, OFFSET, LINEAR, START = map(r16, (2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045))
CURVES = {
    "whole": lambda y: (y ** (1 / G) - OFFSET) / SLOPE,
    "exponent": lambda y: (y ** r16(1 / G) - OFFSET) / SLOPE,
    "inverse": lambda y: (r16(SLOPE**-G) * y) ** (1 / G) - r16(OFFSET / SLOPE),
}
FILL, GREY = "inverse", "whole"


def dot(row, v):
    x = f(row[1] * v[1])
    x = f(row[0] * v[0] + x)
    return f(row[2] * v[2] + x)


def p3(colour, curve):
    v = [f(int(c * 1000 + 0.5 + 1e-9) / 1000) for c in colour]
    v = [c * LINEAR if c < START else (SLOPE * c + OFFSET) ** G for c in v]
    v = [dot(row, v) for row in M1]
    return [c / LINEAR if c < LINEAR * START else CURVES[curve](c) for c in v]


def stop(p):
    v = [look(B, c) for c in p]
    return [255 * look(A, dot(row, v)) for row in M2]


def fill(colour, curve=FILL):
    return tuple(stop(p3(colour, curve)))


def grey(colour, curve=GREY):
    r, g, b = map(h, p3(colour, curve))
    luma = h(h(h(h(0.2126) * r) + h(0.7152) * g) + h(0.0722) * b)
    return stop([luma] * 3)[0]


KNOWN = [
    ("a fill, up to 5 levels off by `exponent`", (0.02317, 0.76712, 0.81787)),
    ("a grey, a level off but by `whole`", (0.86642, 0.47344, 0.43600)),
    ("a fill, 2 levels off by `whole`", (0.66858, 0.80207, 0.94228)),
]


def main():
    seed, out = int(sys.argv[1]), sys.argv[2]
    rng = random.Random(seed)
    colour = lambda: tuple(round(rng.choice([rng.random(), rng.random() ** 3]), 5) for _ in range(3))

    def disputed(value, n):
        found = []
        while len(found) < n:
            c = colour()
            if len({value(c, curve) for curve in CURVES}) > 1:
                found.append(c)
        return found

    greys = disputed(lambda c, curve: round(grey(c, curve)), 180)
    fills = disputed(fill, 126)
    # of the backgrounds, half are disputed
    grounds = [("disputed fill", c) for c in fills[108:]] + [("random", colour()) for _ in range(18)]
    sets = [(f"Y{seed}x{i}", "disputed grey", greys[i * 36 : i * 36 + 36]) for i in range(5)]
    sets += [(f"D{seed}x{i}", "disputed fill", fills[i * 36 : i * 36 + 36]) for i in range(3)]
    sets += [(f"R{seed}x{i}", "random", [colour() for _ in range(36)]) for i in range(4)]
    print("icon\tplace\tpicked\tcolour\tfill\tgrey")
    text = lambda c: "srgb:%.5f,%.5f,%.5f,1.00000" % c

    def row(icon, place, picked, c, is_grey=True):
        print(icon, place, picked, text(c), ",".join("%.2f" % v for v in fill(c)), "%.2f" % grey(c) if is_grey else "-", sep="\t")

    def save(icon, ground, cells, size):
        folder = os.path.join(out, icon, "Icon.icon")
        os.makedirs(folder + "/Assets")
        layers = []
        for i, (x, y, c) in enumerate(cells):
            with open(f"{folder}/Assets/l{i}.svg", "w") as svg:
                svg.write(f'<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg"><rect x="{x}" y="{y}" width="{size}" height="{size}" fill="#FFFFFF"/></svg>')
            layers.append({"image-name": f"l{i}.svg", "name": f"l{i}", "glass": False, "fill": {"solid": text(c)}})
        group = {"layers": layers, "name": "G0", "shadow": {"kind": "none", "opacity": 0.5}, "translucency": {"enabled": False, "value": 0}, "specular": False}
        with open(folder + "/icon.json", "w") as document:
            json.dump({"fill": {"solid": text(ground)}, "groups": [group], "supported-platforms": {"circles": ["watchOS"], "squares": "shared"}}, document, indent=1)

    place = lambda i: (72 + i % 6 * 146, 72 + i // 6 * 146)
    black = (0.0, 0.0, 0.0)
    for icon, picked, colours in sets:
        for i, c in enumerate(colours):
            row(icon, i, picked, c)
        save(icon, black, [(*place(i), c) for i, c in enumerate(colours)], 134)
    for i, (picked, c) in enumerate(grounds):
        row(f"B{seed}x{i:02}", "background", picked, c, False)
        save(f"B{seed}x{i:02}", c, [(400, 400, (1.0, 1.0, 1.0))], 224)
    for i, (picked, c) in enumerate(KNOWN):
        row("Z", i, "known: " + picked, c)
    save("Z", black, [(*place(i), c) for i, (_, c) in enumerate(KNOWN)], 134)


if __name__ == "__main__":
    main()
