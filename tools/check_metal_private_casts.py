#!/usr/bin/env python3
"""check_metal_private_casts.py --llvm-dis PATH DIR...

The metal tool's output for a corpus (DIR/<target>/<source>/out.air, as the harness's gate writes it) has no
addrspacecast from a pointer in no address space (thread memory) to device (1) or threadgroup (3) memory, which
Xcode's output never has: such a cast once read and wrote the wrong memory (instances of a template that differ only
in an address space given another's parameter; a thread pointer to device pointers taken for a device one,
ported-tools 0.0.78 to 0.0.170). Any such cast fails the check: each is printed with its target, source and function."""

import argparse
import collections
import os
import re
import subprocess
import sys

CAST = re.compile(r"addrspacecast \(?(?P<src>[^,()]*?)\* (?P<v>[%@][\w.$]+) to (?P<dst>[^,()]*?) addrspace\((?P<n>[13])\)\*")
DEFINE = re.compile(r'^define [^@]*@("?[\w.$]+"?)\(')


def casts(ir):
    """(function, cast with its values as %v) -> count"""
    out = collections.Counter()
    function = None
    for line in ir.splitlines():
        m = DEFINE.match(line)
        if m:
            function = m.group(1)
        for c in CAST.finditer(line):
            if "addrspace(" not in c.group("src"):
                out[(function, re.sub(r"%[\w.]+", "%v", c.group(0)))] += 1
    return out


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--llvm-dis", required=True)
    p.add_argument("dirs", nargs="+")
    a = p.parse_args()
    bad = 0
    for d in a.dirs:
        for target in sorted(os.listdir(d)):
            tdir = os.path.join(d, target)
            if not os.path.isdir(tdir):
                continue
            for root, _, files in os.walk(tdir):
                if "out.air" not in files:
                    continue
                src = os.path.relpath(root, tdir)
                ir = subprocess.run([a.llvm_dis, os.path.join(root, "out.air"), "-o", "-"], capture_output=True, text=True, check=True).stdout
                for (function, cast), n in sorted(casts(ir).items()):
                    print(f"{target}\t{src}\t{function}\t{cast}\t{n}")
                    bad += n
    print(f"{bad} casts of a thread pointer to device or threadgroup memory")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
