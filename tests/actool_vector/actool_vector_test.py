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
            want = [(True, True, True), (False, True, True), (True, False, False)] if warning else [(True, False, False)] * 3
            if runs != want:
                wrong.append("in doubt, %s: strict, refusing doubts, relaxed: (compiled, its warning, any) %s, not %s" % (name, runs, want))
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
    failures += in_doubt(tool, strict)
    for f in failures:
        print(f)
    print("%d of %d compiled as Xcode does" % (count - len([f for f in failures if "strict" not in f]), count))
    if unchecked:
        print("not checked strict, refused without a colour profile of the Mac's: " + ", ".join(sorted(set(unchecked))))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
