"""pick_wide.py SEED OUT: a test for the Display P3 colours of an SVG drawn flat and for the warning beside a step (icon-renderer.md, "The way
back"). Ten icons of 36 squares: five of random colours (the first of them all inside sRGB, so that Tintable keeps its group in 8 bits), one
of colours of three decimals at most, two with colours of a `style` attribute and a stroke, and two of colours beside a step as hard.py
picks them. No rule's prediction is used to pick them. A line per colour goes to standard output.

    pick_wide.py 84407 OUT    (wide-84407.tsv), picked and pushed before Xcode draws it
"""
import json, os, sys

import numpy as np

import pick as P


def exact(c):
    l = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    y = l @ np.array(P.M2, float).T
    a = np.abs(y)
    return np.copysign(np.where(a <= 0.0031308, 12.92 * a, 1.055 * np.maximum(a, 1e-12) ** 0.41667 - 0.055), y)


def places(p):
    """How far each component is from the nearest step of the filter's tables, in last places of single precision."""
    a = np.maximum(np.abs(p), 1e-4)
    half = np.spacing(a.astype(np.float16)).astype(float)
    step = (np.round((a / half - 7.5) / 8) * 8 + 7.5) * half
    return (a - step) / np.spacing(a.astype(np.float32)).astype(float)


def main():
    seed, out = int(sys.argv[1]), sys.argv[2]
    rng = np.random.default_rng(seed)
    some = lambda n: np.round(rng.random((n, 3)) * 10000).astype(int)
    inside = lambda c: c[((exact(c / 10000) > 0) & (exact(c / 10000) < 1)).all(1)]
    icons = [("inside", inside(some(2000))[:36])] + [("random", some(36)) for _ in range(4)]
    icons += [("three decimals", np.round(rng.random((36, 3)) * 1000).astype(int) * 10)]
    icons += [("style", some(36)), ("stroke", some(36))]
    beside = np.zeros((0, 3), int)
    while len(beside) < 72:
        c = some(2000000)
        m = np.abs(places(exact(c / 10000)))
        beside = np.concatenate([beside, c[((m <= 3).sum(1) == 1) & ((m <= 30).sum(1) == 1) & (np.abs(exact(c / 10000)) > 0.04).all(1)]])
    icons += [("beside", beside[:36]), ("beside", beside[36:72])]
    print("icon\tplace\tpicked\tcolour")
    for n, (why, colours) in enumerate(icons):
        icon, shapes = f"Q{seed}x{n}", ""
        for i, c in enumerate(colours):
            x, y, text = 72 + i % 6 * 146, 72 + i // 6 * 146, "display-p3 %.4f %.4f %.4f" % tuple(v / 10000 for v in c)
            print(icon, i, why, text, sep="\t")
            box = f'<rect x="{x}" y="{y}" width="134" height="134"'
            shapes += {"style": f'{box} style="fill:color({text})"/>', "stroke": f'<path d="M{x} {y + 67}h134" stroke-width="134" stroke="color({text})"/>'}.get(why, f'{box} fill="color({text})"/>')
        folder = os.path.join(out, icon, "Icon.icon")
        os.makedirs(folder + "/Assets")
        with open(folder + "/Assets/l0.svg", "w") as svg:
            svg.write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">' + shapes + "</svg>")
        group = {"layers": [{"image-name": "l0.svg", "name": "l0", "glass": False}], "name": "G0", "shadow": {"kind": "none", "opacity": 0.5}, "translucency": {"enabled": False, "value": 0}, "specular": False}
        with open(folder + "/icon.json", "w") as document:
            json.dump({"fill": {"solid": "srgb:0.50000,0.50000,0.50000,1.00000"}, "groups": [group], "supported-platforms": {"circles": ["watchOS"], "squares": "shared"}}, document, indent=1)


if __name__ == "__main__":
    main()
