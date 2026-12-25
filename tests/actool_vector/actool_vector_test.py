#!/usr/bin/env python3
"""Vector image sets (PDF, SVG), symbol sets and texture sets through this
repository's actool, against Xcode 27.2's output (expected/, from
update_expected.py): every file and every rendition the same, but for the
pixels of the bitmaps it draws and a PDF's stored bytes
(tools/xcode_equivalence.py vector_car_digest), with
--config=relax_actool_vector and --config=relax_actool_texture. Without
them, byte for byte what Xcode writes (exact.json), or refused (REFUSED);
strict runs of PDFs need the Mac's colour profiles, in DEVELOPER_DIR, and
are refused by the name of the one that's missing.

    python3 tests/actool_vector/actool_vector_test.py PATH/TO/actool
"""

import json
import os
import sys
import tempfile

from common import HERE, cases, compile_catalog, digests, exact, MISSING, platforms

# The cases with something in them this actool doesn't write exactly.
REFUSED = {"gradients-in-doubt", "rectangles-in-doubt", "texture", "texture-kinds"}


def main(argv):
    if len(argv) != 1:
        sys.exit(__doc__)
    tool = [os.path.abspath(argv[0])]
    relaxed = dict(os.environ, RULES_APPLECROSS_RELAX_ACTOOL_VECTOR="1", RULES_APPLECROSS_RELAX_ACTOOL_TEXTURE="1")
    strict = {k: v for k, v in os.environ.items() if not k.startswith("RULES_APPLECROSS_RELAX") and k != "RULES_APPLECROSS_RESOURCE_OUTPUT_MODE"}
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
            if status and any(refusal in log for refusal in MISSING.values()):
                unchecked.append(case)
            elif (status != 0) != (case in REFUSED):
                failures.append("%s %s: %s strict:\n%s" % (case, platform, "refused" if status else "compiled", log))
            elif status == 0:
                want = whole[case][platform]
                different = sorted(p for p in set(want) | set(files) if files.get(p) not in want.get(p, []))
                if different:
                    failures.append("%s %s: strict, not byte for byte Xcode's: %s" % (case, platform, ", ".join(different)))
    for f in failures:
        print(f)
    print("%d of %d compiled as Xcode does" % (count - len([f for f in failures if "strict" not in f]), count))
    if unchecked:
        print("not checked strict, refused without a colour profile of the Mac's: " + ", ".join(sorted(set(unchecked))))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
