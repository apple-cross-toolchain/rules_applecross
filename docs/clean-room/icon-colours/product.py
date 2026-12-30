"""product.py SEED OUT N: N icons of 36 flat colours of our own each, for the second step of a fill's colour (icon-renderer.md, "A product beside
a step"). The first three quarters have one channel whose product with the matrix, calculated exactly, lies within 4 parts of a step of the
second table, a part being half a place of single precision of each of its three terms together; the last nine are random. No colour lies near
a step of the first table. A line per colour goes to standard output, with the channel and its distance in parts.

    product.py 38113 OUT 2    to learn from (product-38113.tsv)
    product.py 95561 OUT 1    the test (product-95561.tsv)
"""
import json, os, sys
import numpy as np
import pick as P

M = np.array(P.M2, float)
def product(c):
    p = P.p3(c); l = P.look(P.B, p); y = l @ M.T; parts = (np.abs(l[:, None, :] * M[None])).sum(2) / 2**24
    a = np.maximum(np.abs(y), 1e-5); s = np.spacing(a.astype(np.float16)).astype(float); k = a / s
    tie = (np.round((k - 7.5) / 8) * 8 + 7.5) * s
    return p, y, (a - tie) / parts
def main():
    seed, out, n = int(sys.argv[1]), sys.argv[2], int(sys.argv[3]); rng = np.random.default_rng(seed); near = []
    while len(near) < 27 * n:
        v = rng.random((400000, 3)); c = np.round(np.where(rng.random((400000, 3)) < .5, v, v**2) * 1000).astype(int); p, y, d = product(c); m = np.abs(d)
        # far from a step of the first table: another half eight places on either side has the same entry
        far = np.all([(P.look(P.B, p + e * 1e-6) == P.look(P.B, p)).all(1) for e in (-1, 1)], 0)
        w = np.nonzero(far & ((m <= 4).sum(1) == 1) & ((m <= 40).sum(1) == 1) & (y > .002).all(1) & (y < .98).all(1))[0]
        near += [(tuple(map(int, c[i])), int(m[i].argmin()), float(d[i][m[i].argmin()])) for i in w]
    head = '<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">'
    fill = lambda c: "srgb:%.5f,%.5f,%.5f,1.00000" % tuple(v / 1000 for v in c); print("icon\tplace\tcolour\tchannel\tparts")
    for i in range(n):
        icon = f"M{seed}x{i}"; d = f"{out}/{icon}/Icon.icon"; os.makedirs(d + "/Assets"); layers = []
        for j, (c, ch, dist) in enumerate(near[27 * i:27 * i + 27] + [(tuple(map(int, rng.integers(0, 1001, 3))), -1, 0.0) for _ in range(9)]):
            x, y = 72 + j % 6 * 146, 72 + j // 6 * 146; print(icon, j, fill(c), ch, "%.3f" % dist, sep="\t")
            open(f"{d}/Assets/l{j}.svg", "w").write(f'{head}<rect x="{x}" y="{y}" width="134" height="134" fill="#FFFFFF"/></svg>')
            layers.append({"image-name": f"l{j}.svg", "name": f"l{j}", "glass": False, "fill": {"solid": fill(c)}})
        group = {"layers": layers, "name": "G0", "shadow": {"kind": "none", "opacity": 0.5}, "translucency": {"enabled": False, "value": 0}, "specular": False}
        json.dump({"fill": {"solid": fill((500, 500, 500))}, "groups": [group], "supported-platforms": {"circles": ["watchOS"], "squares": "shared"}}, open(d + "/icon.json", "w"), indent=1)
main()
