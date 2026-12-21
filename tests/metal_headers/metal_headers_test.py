"""Each header that metal's gen/gen_NAME.py writes, include/__metal_NAME.h, is what the generator prints today.

usage: python3 tests/metal_headers/metal_headers_test.py  (tools/ci.sh runs it with the ported tools)
"""

import pathlib
import subprocess
import sys
import unittest

METAL = pathlib.Path(__file__).resolve().parents[2] / "tools/apple_tools/crates/metal"


class MetalHeadersTest(unittest.TestCase):
    def test_headers_match_their_generators(self):
        generators = sorted((METAL / "gen").glob("gen_*.py"))
        self.assertGreaterEqual(len(generators), 3)  # (math, simd, textures: an empty glob isn't a pass)
        for generator in generators:
            header = METAL / "include" / f"__metal_{generator.stem.removeprefix('gen_')}.h"
            with self.subTest(header=header.name):
                printed = subprocess.run([sys.executable, str(generator)], capture_output=True, check=True).stdout
                # (not assertEqual: a diff of 200 KB helps nobody)
                self.assertTrue(header.read_bytes() == printed, f"run python3 gen/{generator.name} > include/{header.name} in {METAL}")


if __name__ == "__main__":
    unittest.main(verbosity=2)
