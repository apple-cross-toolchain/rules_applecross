#!/usr/bin/env python3
"""Asset catalogs through this repository's actool, against Xcode 27.2's
output (expected/, from update_expected.py): every file the same, up to
what Xcode itself varies (tools/xcode_equivalence.py), and refused where
Xcode reports errors (expected/<case>/<platform>/refused.txt). A case with a
relax.txt is refused without the variables it names, and compiled as Xcode
does with them; if expected/ has an unmeasured.txt instead of Xcode's output,
that it compiles with them is all there is to check. A case with a not-yet.txt
is one Xcode compiles and this actool refuses, with the words of that file:
without the refusal it would write something else.

    python3 tests/actool_catalog/actool_catalog_test.py PATH/TO/actool
"""

import os
import sys
import tempfile

from common import HERE, cases, compile_catalog, differences, relaxations


def main(argv):
    if len(argv) != 1:
        sys.exit(__doc__)
    tool = [os.path.abspath(argv[0])]
    failures, count = [], 0
    for case, catalog, icon, platforms in cases():
        for platform in platforms:
            count += 1
            expected = os.path.join(HERE, "expected", case, platform)
            with tempfile.TemporaryDirectory() as out:
                status, log = compile_catalog(tool, catalog, icon, platform, out)
                if os.path.exists(os.path.join(expected, "refused.txt")):
                    if status == 0:
                        failures.append("%s %s: compiled, where Xcode reports errors" % (case, platform))
                    continue
                not_yet = os.path.join(HERE, "cases", case, "not-yet.txt")
                if os.path.exists(not_yet):
                    words = open(not_yet).read().strip()
                    if status == 0 or words not in log:
                        failures.append("%s %s: not refused with \"%s\":\n%s" % (case, platform, words, log))
                    continue
                relax = relaxations(case)
                if relax:
                    if status == 0:
                        failures.append("%s %s: compiled without %s" % (case, platform, " ".join(relax)))
                        continue
                    with tempfile.TemporaryDirectory() as relaxed_out:
                        status, log = compile_catalog(tool, catalog, icon, platform, relaxed_out, relax)
                        measured = not os.path.exists(os.path.join(expected, "unmeasured.txt"))
                        different = differences(expected, relaxed_out) if status == 0 and measured else []
                    if status:
                        failures.append("%s %s: refused with %s:\n%s" % (case, platform, " ".join(relax), log))
                    elif different:
                        failures.append("%s %s: with %s: %s" % (case, platform, " ".join(relax), "; ".join(different)))
                    continue
                if status:
                    failures.append("%s %s: refused:\n%s" % (case, platform, log))
                    continue
                different = differences(expected, out)
                if different:
                    failures.append("%s %s: %s" % (case, platform, "; ".join(different)))
    for f in failures:
        print(f)
    print("%d of %d compiled as Xcode does, or refused as expected" % (count - len(failures), count))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
