"""edges.py SEED OUT NDARK NWHITE NLIGHT: icons of one background colour and a small square in the middle, for the thin line Xcode draws along
the icon's outer edge (icon-renderer.md, "The edge's line"). It shows over a dark background (lightness 0.2 or less in Display P3) and, in
black, over a white one (more than 0.99); over the others there is none. Colours of our own, at random within each kind. A line per icon goes to
standard output.

    edges.py 23733 OUT 0 10 0     white backgrounds to learn from (edges-23733.tsv)
    edges.py 72170 OUT 20 6 4     the test, not looked at before the rule is pushed (edges-72170.tsv)
"""
import json, os, sys

import numpy as np

import pick as P

seed, out, dark, white, light = int(sys.argv[1]), sys.argv[2], *map(int, sys.argv[3:6])
rng = np.random.default_rng(seed)
of = lambda c: (P.p3(c).max(-1) + P.p3(c).min(-1)) / 2


def some(kind, n):
    found = []
    while len(found) < n:
        c = rng.integers(970, 1001, (4000, 3)) if kind == "white" else np.round(rng.random((4000, 3)) ** (2 if kind == "dark" else 1) * 1000).astype(int)
        l = of(c)
        # away from the limits themselves, which are another rule's
        ok = (l < 0.195) if kind == "dark" else (l > 0.9905) if kind == "white" else (l > 0.205) & (l < 0.985)
        found += [tuple(map(int, v)) for v in np.unique(c[ok], axis=0)[rng.permutation(int(len(np.unique(c[ok], axis=0))))][:n]]
    return [(kind, c) for c in found[:n]]


print("icon\tkind\tcolour")
for i, (kind, c) in enumerate(some("dark", dark) + some("white", white) + some("light", light)):
    icon, colour = f"L{seed}x{i:02}", "srgb:%.5f,%.5f,%.5f,1.00000" % tuple(v / 1000 for v in c)
    print(icon, kind, colour, sep="\t")
    folder = os.path.join(out, icon, "Icon.icon")
    os.makedirs(folder + "/Assets")
    with open(folder + "/Assets/l0.svg", "w") as svg:
        svg.write('<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg"><rect x="400" y="400" width="224" height="224" fill="#808080"/></svg>')
    group = {"layers": [{"image-name": "l0.svg", "name": "l0", "glass": False}], "name": "G0", "shadow": {"kind": "none", "opacity": 0.5}, "translucency": {"enabled": False, "value": 0}, "specular": False}
    with open(folder + "/icon.json", "w") as document:
        json.dump({"fill": {"solid": colour}, "groups": [group], "supported-platforms": {"circles": ["watchOS"], "squares": "shared"}}, document, indent=1)
