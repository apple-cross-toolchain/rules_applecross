#!/usr/bin/env python3
"""Vector image sets (PDF, SVG), symbol sets and texture sets through this
repository's actool, against Xcode 27.2's output (expected/, from
update_expected.py): every file and every rendition the same, but for the
pixels of the bitmaps it draws and a PDF's stored bytes
(tools/xcode_equivalence.py vector_car_digest), with
--config=relax_actool_vector and --config=relax_actool_texture. Without
them, byte for byte what Xcode writes (exact.json), or refused (REFUSED);
strict runs of PDFs need the Mac's colour profiles, in DEVELOPER_DIR, and
are refused by the name of the one that's missing. What compiles with a
warning that it may differ from Xcode's is refused with
--config=strict_actool_vector, and nothing else is (DOUBTFUL, and every case).
What is refused is refused in one go, a line for each asset, and what is drawn
only relaxed is named by a warning (listed).

    python3 tests/actool_vector/actool_vector_test.py PATH/TO/actool
"""

import json
import os
import sys
import tempfile

from common import HERE, cases, compile_catalog, digests, exact, MISSING, platforms

# The cases with something in them this actool doesn't write exactly.
REFUSED = {"texture", "texture-kinds"}

# A drawing of each kind strict mode warns of, and part of the warning.
SVG = '<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="%d" viewBox="0 0 %d %d"><path fill-rule="%s" d="%s"/></svg>'
DOUBTFUL = {
    "a rectangle's foot": (29, "nonzero", "M6.5118 29h9.48v-8.89h-9.48v8.89zm3.85 3v2h4.11v-2h-4.11z", "a rectangle on its lower edge"),
    "edges on each other": (16, "evenodd", "M12 2L13 15L13 3L5 5L15 4L11 6L13 9z", "outline runs along itself"),
    "a cut": (16, "nonzero", "M8 10L4 5L2 9L10 14L7 2L14 4zM12 7L3 9L4 8L5 12L7 1L2 11L13 12zM13 13L1 6L3 7L3 15z", "cross or touch at one place"),
    "a near-level edge": (40, "nonzero", "M6.14502 38.47803L39.3359 38.6311L35.5591 38.48511z", "an edge that is almost level"),
    "a stroke off level by a hair": (28, 'nonzero" fill="none" stroke="#000" stroke-width="3', "M2 6.75L20 6.7501", "a stroke that is level or upright but for a hair"),
}
PLAIN = (16, "nonzero", "M2 2L14 3L8 13z", None)


def in_doubt(tool, strict):
    """What is wrong with the warnings, and with what refuses them."""
    refuse = dict(strict, RULES_APPLECROSS_STRICT_ACTOOL_VECTOR="1")
    both = dict(refuse, RULES_APPLECROSS_RELAX_ACTOOL_VECTOR="1")
    info = {"info": {"version": 1, "author": "xcode"}}
    wrong = []
    for name, (size, rule, path, warning) in dict(DOUBTFUL, plain=PLAIN).items():
        with tempfile.TemporaryDirectory() as root:
            image = os.path.join(root, "Assets.xcassets", "i.imageset")
            os.makedirs(image)
            for directory, contents in ((os.path.dirname(image), info), (image, dict(info, images=[{"idiom": "universal", "filename": "i.svg"}]))):
                with open(os.path.join(directory, "Contents.json"), "w") as f:
                    json.dump(contents, f)
            with open(os.path.join(image, "i.svg"), "w") as f:
                f.write(SVG % (size, size, size, size, rule, path))
            runs = []
            for i, env in enumerate((strict, refuse, both)):
                out = os.path.join(root, "out%d" % i)
                os.makedirs(out)
                status, log = compile_catalog(tool, os.path.dirname(image), "sim", out, env)
                runs.append((status == 0, bool(warning) and warning in log, "may differ from Xcode's" in log))
            want = [(True, True, True), (False, True, True), (True, True, True)] if warning else [(True, False, False)] * 3
            if runs != want:
                wrong.append("in doubt, %s: strict, refusing doubts, relaxed: (compiled, its warning, any) %s, not %s" % (name, runs, want))
    return wrong


def listed(tool, strict):
    """What is wrong with the list of a catalog's refused assets, and with the
    warnings of those drawn relaxed."""
    info = {"info": {"version": 1, "author": "xcode"}}
    svg = '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><path fill="none" stroke="#000" d="M2 2L14 %d" stroke-dasharray="%s"/></svg>'
    dashed, plain = svg % (3, "3 2"), svg % (13, "none")
    image = lambda *files: {"images": [{"idiom": "universal", "filename": f, "scale": "%dx" % (i + 1)} for i, f in enumerate(files)]}
    sets = {
        "b.imageset": (image("b.svg"), {"b.svg": dashed}),
        "a.imageset": (image("a.svg", "a2.svg"), {"a.svg": dashed, "a2.svg": dashed}),
        "fine.imageset": (image("fine.svg"), {"fine.svg": plain}),
        "Colour.colorset": ({"colors": [{"idiom": "universal", "color": {"color-space": "srgb", "components": {"red": "0", "green": "0", "blue": "0", "alpha": "1"}}}], "other": 1}, {}),
        "Data.dataset": ({"data": [{"idiom": "universal", "filename": f} for f in ("x.txt", "y.txt")]}, {"x.txt": "x", "y.txt": "y"}),
        "Odd.unknownset": ({}, {}),
        "Folder/c.imageset": (dict(image("c.svg"), odd=[]), {"c.svg": plain}),
    }
    wrong = []
    with tempfile.TemporaryDirectory() as root:
        def write(catalog, names):
            for name in ["."] + list(names):
                contents, files = sets.get(name, ({}, {}))
                directory = os.path.join(root, catalog, name)
                os.makedirs(directory, exist_ok=True)
                for file, text in dict(files, **{"Contents.json": json.dumps(dict(info, **contents))}).items():
                    with open(os.path.join(directory, file), "w") as f:
                        f.write(text)
            return os.path.join(root, catalog)
        drawing = "this vector image holds more than this actool is known to draw as Xcode does"
        want = [
            ("Colour.colorset", "the other key of a colour set"),
            ("Data.dataset", "a data set of more than one file"),
            ("Folder/c.imageset", "the odd key of an image set"),
            ("Odd.unknownset", "this kind of asset"),
            ("a.imageset/a.svg", drawing),
            ("b.imageset/b.svg", drawing),
        ]
        out = os.path.join(root, "all")
        os.makedirs(out)
        catalog = write("All.xcassets", sets)
        status, log = compile_catalog(tool, catalog, "sim", out, strict)
        lines = [line for line in log.splitlines() if line.startswith(("error: ", "note: "))]
        right = len(lines) == len(want) + 2 and all(line.startswith("error: %s/%s: %s" % (catalog, name, why)) for line, (name, why) in zip(lines, want))
        if status == 0 or os.listdir(out) or not right or not lines[-1].startswith("note: %d assets refused" % len(want)):
            wrong.append("strict, every refused asset listed: status %d, %s written:\n%s" % (status, os.listdir(out), log))
        # Icons too, which a catalog may have several of.
        icons = os.path.join(root, "Icons.xcassets")
        for name in ("one.iconset", "two.iconset"):
            os.makedirs(os.path.join(icons, name))
        out = os.path.join(root, "icons")
        os.makedirs(out)
        status, log = compile_catalog(tool, write("Icons.xcassets", ["b.imageset"]), "mac", out, strict)
        named = [line.split(": ")[1] for line in log.splitlines() if line.startswith("error: ")]
        if status == 0 or named != [os.path.join(icons, n) for n in ("b.imageset/b.svg", "one.iconset", "two.iconset")]:
            wrong.append("strict, every refused icon listed: status %d:\n%s" % (status, log))
        # One alone is said without a count, as before there was a list.
        out = os.path.join(root, "one")
        os.makedirs(out)
        status, log = compile_catalog(tool, write("One.xcassets", ["b.imageset", "fine.imageset"]), "sim", out, strict)
        if status == 0 or log.count("error: ") != 1 or "assets refused" in log:
            wrong.append("strict, one refused asset: status %d:\n%s" % (status, log))
        # Relaxed, each image not known to be Xcode's is named, once for all its bitmaps.
        out = os.path.join(root, "relaxed")
        os.makedirs(out)
        status, log = compile_catalog(tool, write("Relaxed.xcassets", ["a.imageset", "b.imageset", "fine.imageset"]), "sim", out, dict(strict, RULES_APPLECROSS_RELAX_ACTOOL_VECTOR="1"))
        warned = [os.path.basename(line.split(": ")[1]) for line in log.splitlines() if line.startswith("warning: ")]
        if status or warned != ["a.svg", "a2.svg", "b.svg"]:
            wrong.append("strict but for vector images, those drawn here warned of: status %d:\n%s" % (status, log))
        # What xcbuild's actool compiles instead isn't drawn here.
        out = os.path.join(root, "xcbuild")
        os.makedirs(out)
        _, log = compile_catalog(tool, write("Xcbuild.xcassets", ["b.imageset", "Colour.colorset", "Data.dataset"]), "sim", out, dict(strict, RULES_APPLECROSS_RELAX_ACTOOL_VECTOR="1", RULES_APPLECROSS_RELAX_ACTOOL_XCBUILD="1"))
        if "warning: " in log or log.count("note: ") != 3 or "2 assets refused; compiling with xcbuild's actool instead" not in log:
            wrong.append("xcbuild's actool instead, and why:\n%s" % log)
    return wrong


def main(argv):
    if len(argv) != 1:
        sys.exit(__doc__)
    tool = [os.path.abspath(argv[0])]
    relaxed = dict(os.environ, RULES_APPLECROSS_RELAX_ACTOOL_VECTOR="1", RULES_APPLECROSS_RELAX_ACTOOL_TEXTURE="1")
    strict = {k: v for k, v in os.environ.items() if not k.startswith(("RULES_APPLECROSS_RELAX", "RULES_APPLECROSS_STRICT")) and k != "RULES_APPLECROSS_RESOURCE_OUTPUT_MODE"}
    failures, unchecked, count = [], [], 0
    with open(os.path.join(HERE, "exact.json")) as f:
        whole = json.load(f)
    for case, catalog in cases():
        expected = {}
        with open(os.path.join(HERE, "expected", case + ".txt")) as f:
            for line in f:
                key, digest = line.split(": ", 1)
                platform, path = json.loads(key)
                expected.setdefault(platform, {})[path] = json.loads(digest)
        for platform in platforms(case):
            count += 1
            with tempfile.TemporaryDirectory() as out:
                status, log = compile_catalog(tool, catalog, platform, out, relaxed)
                if status:
                    failures.append("%s %s: refused:\n%s" % (case, platform, log))
                    continue
                ours = json.loads(json.dumps(digests(out)))
            want = expected[platform]
            different = sorted(p for p in set(want) | set(ours) if want.get(p) != ours.get(p))
            if different:
                failures.append("%s %s: different from Xcode's: %s" % (case, platform, ", ".join(different)))
        for platform in platforms(case):
            with tempfile.TemporaryDirectory() as out:
                status, log = compile_catalog(tool, catalog, platform, out, strict)
                files = exact(out)
            with tempfile.TemporaryDirectory() as out:
                refused, _ = compile_catalog(tool, catalog, platform, out, dict(strict, RULES_APPLECROSS_STRICT_ACTOOL_VECTOR="1"))
                if (refused != 0) != (status != 0 or "may differ from Xcode's" in log):
                    failures.append("%s %s: strict, with doubts refused: %s" % (case, platform, "refused" if refused else "compiled"))
            if status and any(refusal in log for refusal in MISSING.values()):
                unchecked.append(case)
            elif (status != 0) != (case in REFUSED):
                failures.append("%s %s: %s strict:\n%s" % (case, platform, "refused" if status else "compiled", log))
            elif status == 0:
                want = whole[case][platform]
                different = sorted(p for p in set(want) | set(files) if files.get(p) not in want.get(p, []))
                if different:
                    failures.append("%s %s: strict, not byte for byte Xcode's: %s" % (case, platform, ", ".join(different)))
    failures += in_doubt(tool, strict) + listed(tool, strict)
    for f in failures:
        print(f)
    print("%d of %d compiled as Xcode does" % (count - len([f for f in failures if "strict" not in f]), count))
    if unchecked:
        print("not checked strict, refused without a colour profile of the Mac's: " + ", ".join(sorted(set(unchecked))))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
