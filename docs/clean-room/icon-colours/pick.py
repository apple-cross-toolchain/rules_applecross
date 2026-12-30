"""pick.py SEED OUT: an untouched set for the rule by which a document's colour is drawn (icon-renderer.md, "Colours beside a step").

Writes icons of flat fills to OUT, for Xcode to compile, and to standard output one line per colour with what the renderer is to give:
the fill's stop in 255ths before the dither, and Tintable's grey in 255ths. The rule: sRGB's decode, the matrix, and
`1.055 y^0.41667 - 0.055`, all in single precision (`converted` in src/glass.rs). `pick.py again FILE` writes FILE's lines with what the
rule gives now. The colours are

- picked where the rule and a rival disagree, as many for each rival, more of them about the grey than about the fill;
- picked beside 0.0031308, where the curve's straight part ends, half of them on either side;
- the two ends, 0 and 1, and two of a document's own Display P3 colours, which go another way;
- random.

The rivals differ from the rule in one thing each, but for the last two:

- 1/2.4, 0.4167, 0.416667, 0.41666: that exponent
- double: the decode in double precision, and the matrix green first
- steps: the rule, but each operation rounded by itself
- 0.03928: the straight part ends there in the decode, and at 0.03928 / 12.92 in the encode, as sRGB's first draft had it
- profile: the decode by the profile's curve, its numbers in 65536ths
- inverse: that decode, and (r(a^-g) y)^(1/g) - r(b/a), r to 65536ths: the rule seed 71503 was picked for
- whole: that decode, and its curve inverted with its numbers whole: the rule of that seed's greys

The matrices and the steps repeat src/glass.rs, whose filter tables (glass_data.rs) are read. Needs numpy.
"""
import json, os, re, sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = open(os.path.join(HERE, "../../../tools/apple_tools/crates/actool/src/glass_data.rs")).read()


def table(name):
    body = re.search(r"const " + name + r": \[u16; 4096\] = \[(.*?)\];", DATA, re.S)[1]
    return np.array([int(v, 0) for v in re.findall(r"0x[0-9a-f]+|\d+", body)], np.uint16).view(np.float16).astype(float)


def h(v):
    return np.asarray(v, float).astype(np.float16).astype(float)


def f(v):
    return np.asarray(v, float).astype(np.float32).astype(float)


def r16(v):
    return round(v * 65536) / 65536


def step(v):
    return (np.abs(v).astype(np.float16).view(np.uint16) >> 3).astype(int)


def look(t, v):
    return np.copysign(t[step(v)], v)


A, B = table("FILTER_A"), table("FILTER_B")
M1, M2 = (
    [[float(np.float32(v)) for v in re.findall(r"-?\d+\.\d+(?:e-?\d+)?", row)] for row in re.search(r"const " + n + r": [^=]*= \[(.*?)\];", DATA)[1].split("], [")]
    for n in ("M1", "M2")
)
G, SLOPE, OFFSET, LINEAR, START = map(r16, (2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045))
END = 0.0031308


def decode(v, end=0.04045):
    return np.where(v <= end, v / 12.92, ((np.maximum(v, 0) + 0.055) / 1.055) ** 2.4)


def profile(v):
    return np.where(v < START, v * LINEAR, (SLOPE * np.maximum(v, 0) + OFFSET) ** G)


def encode(power, end=END):
    return lambda y: f(np.where(y <= end, 12.92 * y, 1.055 * np.maximum(y, 1e-9) ** power - 0.055))


def inverted(curve):
    return lambda y: np.where(y < LINEAR * START, y / LINEAR, curve(np.maximum(y, 1e-9)))


F32 = np.float32


def single(v):
    v = v.astype(F32)
    base = f(v.astype(float) * float(F32(1 / 1.055)) + float(F32(0.055 / 1.055)))
    return np.where(v <= F32(0.04045), v / F32(12.92), f(base ** float(F32(2.4))))


def single_steps(v):
    v = v.astype(F32)
    return np.where(v <= F32(0.04045), v / F32(12.92), f(((v + F32(0.055)) / F32(1.055)).astype(float) ** float(F32(2.4))))


def encode_steps(y):
    y = y.astype(F32)
    return np.where(y <= F32(END), F32(12.92) * y, F32(1.055) * f(np.maximum(y, F32(1e-9)).astype(float) ** float(F32(0.41667))).astype(F32) - F32(0.055)).astype(float)


CURVES = {
    "rule": (single, encode(0.41667)),
    "1/2.4": (single, encode(1 / 2.4)),
    "0.4167": (single, encode(0.4167)),
    "0.416667": (single, encode(0.416667)),
    "0.41666": (single, encode(0.41666)),
    "double": (decode, encode(0.41667)),
    "steps": (single_steps, encode_steps),
    "0.03928": (lambda v: decode(v, 0.03928), encode(0.41667, 0.03928 / 12.92)),
    "profile": (profile, encode(0.41667)),
    "inverse": (profile, inverted(lambda y: (r16(SLOPE**-G) * y) ** (1 / G) - r16(OFFSET / SLOPE))),
    "whole": (profile, inverted(lambda y: (y ** (1 / G) - OFFSET) / SLOPE)),
}


def dot(row, v, order=(1, 0, 2)):
    a, b, c = order
    x = f(row[a] * v[..., a])
    x = f(row[b] * v[..., b] + x)
    return f(row[c] * v[..., c] + x)


def light(colours, curve="rule"):
    """The linear Display P3 of colours given in thousandths."""
    v = f(CURVES[curve][0](f(np.asarray(colours) / 1000)))
    order = (1, 0, 2) if curve in ("double", "inverse", "whole") else (0, 1, 2)
    return np.stack([dot(row, v, order) for row in M1], -1)


def p3(colours, curve="rule"):
    return CURVES[curve][1](light(colours, curve))


def stop(p):
    v = look(B, p)
    return 255 * np.stack([look(A, dot(row, v)) for row in M2], -1)


def fill(colours, curve="rule"):
    return stop(p3(colours, curve))


def tint(p):
    p = h(p)
    luma = h(h(h(h(0.2126) * p[..., 0]) + h(0.7152) * p[..., 1]) + h(0.0722) * p[..., 2])
    return stop(np.stack([luma] * 3, -1))[..., 0]


def grey(colours, curve="rule"):
    return tint(p3(colours, curve))


KNOWN = [
    ("a fill, up to 5 levels off with 1/g in 65536ths", (23, 767, 818)),
    ("a grey, off by `inverse`", (866, 473, 436)),
    ("a fill, 2 levels off by `whole`", (669, 802, 942)),
    ("a grey, off without the last single precision", (5, 622, 338)),
    ("a grey, off without the last single precision", (190, 876, 235)),
]
ENDS = [(0, 0, 0), (1000, 1000, 1000), (1000, 0, 0), (0, 1000, 0), (0, 0, 1000), (0, 1000, 1000), (1000, 0, 1000), (1000, 1000, 0)]
OWN = [(100, 950, 200), (980, 120, 60)]
RIVALS = [curve for curve in CURVES if curve != "rule"]


def again(file):
    lines = open(file).read().splitlines()
    print(lines[0])
    for line in lines[1:]:
        icon, place, picked, c, _, old = line.split("\t")
        own, c = c.startswith("display-p3"), np.round(np.array(c.split(":")[1].split(",")[:3], float) * 1000).astype(int)
        p = f(c / 1000) if own else p3(c)
        print(icon, place, picked, line.split("\t")[3], ",".join("%.2f" % v for v in stop(p)), "%.2f" % tint(p) if old != "-" else "-", sep="\t")


def main():
    if sys.argv[1] == "again":
        return again(sys.argv[2])
    seed, out = int(sys.argv[1]), sys.argv[2]
    rng = np.random.default_rng(seed)

    def colours(n):
        v = rng.random((n, 3))
        return np.round(np.where(rng.random((n, 3)) < 0.5, v, v**3) * 1000).astype(int)

    def disputed(value, n):
        # n colours for each rival, that rival's own first: the rarest is looked for longest
        found = {rival: [] for rival in RIVALS}
        for _ in range(100):
            lacking = [rival for rival in RIVALS if len(found[rival]) < n]
            if not lacking:
                break
            c = colours(100000)
            ours, taken = value(c, "rule"), np.zeros(len(c), bool)
            for rival in sorted(lacking, key=lambda rival: len(found[rival])):
                off = value(c, rival) != ours
                where = np.nonzero((off.any(-1) if off.ndim > 1 else off) & ~taken)[0][: n - len(found[rival])]
                taken[where] = True
                found[rival] += [tuple(map(int, c[i])) for i in where]
        print({rival: len(v) for rival, v in found.items()}, file=sys.stderr)
        return [(rival, v[i]) for i in range(n) for rival, v in found.items() if i < len(v)]

    greys = [("disputed grey: " + rival, c) for rival, c in disputed(lambda c, curve: np.round(grey(c, curve)), 20)]
    fills = [("disputed fill: " + rival, c) for rival, c in disputed(lambda c, curve: np.round(fill(c, curve), 2), 14)]
    dark = []
    for n, c in ((8, colours(20000)), (5, rng.integers(25, 56, (20000, 3)))):
        # one component at least within 6% of the end, and all of them for the greys, which are of all three
        off = light(c) / END - 1
        for side, sign in ("below", -1), ("above", 1):
            near = (np.sign(off) == sign) & (np.abs(off) < (0.06 if n == 8 else 0.25))
            which = np.nonzero(near.any(1) if n == 8 else near.all(1))[0][:n]
            dark += [("dark: " + side, tuple(map(int, c[i]))) for i in which]
    ends = [("end", e) for e in ENDS] + [("own Display P3", o) for o in OWN]
    random = lambda n: [("random", tuple(map(int, v))) for v in colours(n)]
    cells = greys[:180] + fills[:108]
    sets = [((f"Y{seed}x{i // 36}" if i < 180 else f"D{seed}x{i // 36 - 5}"), cells[i : i + 36]) for i in range(0, len(cells), 36)]
    sets += [(f"E{seed}", dark + ends)] + [(f"R{seed}x{i}", random(36)) for i in range(4)]
    # of the backgrounds, half are disputed
    grounds = fills[108:126] + random(18)
    print("icon\tplace\tpicked\tcolour\tfill\tgrey")
    text = lambda c, own=False: ("display-p3" if own else "srgb") + ":%.5f,%.5f,%.5f,1.00000" % tuple(v / 1000 for v in c)

    def row(icon, place, picked, c, is_grey=True):
        own = picked.startswith("own")
        p = f(np.asarray(c) / 1000) if own else p3(c)
        print(icon, place, picked, text(c, own), ",".join("%.2f" % v for v in stop(p)), "%.2f" % tint(p) if is_grey else "-", sep="\t")

    def save(icon, ground, cells, size):
        folder = os.path.join(out, icon, "Icon.icon")
        os.makedirs(folder + "/Assets")
        layers = []
        for i, (x, y, c, own) in enumerate(cells):
            with open(f"{folder}/Assets/l{i}.svg", "w") as svg:
                svg.write(f'<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg"><rect x="{x}" y="{y}" width="{size}" height="{size}" fill="#FFFFFF"/></svg>')
            layers.append({"image-name": f"l{i}.svg", "name": f"l{i}", "glass": False, "fill": {"solid": text(c, own)}})
        group = {"layers": layers, "name": "G0", "shadow": {"kind": "none", "opacity": 0.5}, "translucency": {"enabled": False, "value": 0}, "specular": False}
        with open(folder + "/icon.json", "w") as document:
            json.dump({"fill": {"solid": text(ground)}, "groups": [group], "supported-platforms": {"circles": ["watchOS"], "squares": "shared"}}, document, indent=1)

    place = lambda i: (72 + i % 6 * 146, 72 + i // 6 * 146)
    # a black square doesn't show on black
    ground = lambda icon: (500, 500, 500) if icon[0] == "E" else (0, 0, 0)
    for icon, chosen in sets + [("Z", [("known: " + picked, c) for picked, c in KNOWN])]:
        for i, (picked, c) in enumerate(chosen):
            row(icon, i, picked, c)
        save(icon, ground(icon), [(*place(i), c, picked.startswith("own")) for i, (picked, c) in enumerate(chosen)], 134)
    for i, (picked, c) in enumerate(grounds):
        row(f"B{seed}x{i:02}", "background", picked, c, False)
        save(f"B{seed}x{i:02}", c, [(400, 400, (1000, 1000, 1000), False)], 224)


if __name__ == "__main__":
    main()
