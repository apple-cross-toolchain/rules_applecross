#!/usr/bin/env python3
"""check_metal_private_casts.py --llvm-dis PATH [--allow FILE] DIR...

The metal tool's output for a corpus (DIR/<target>/<source>/out.air, as the harness's gate writes it) has no
addrspacecast from a pointer in no address space (thread memory) to device (1) or threadgroup (3) memory, which
Xcode's output never has: such a cast once read and wrote the wrong memory (instances of a template that differ only
in an address space given another's parameter; a thread pointer to device pointers taken for a device one,
ported-tools 0.0.78 to 0.0.170). The allowlist names the casts known to be correct that Xcode only lacks by typing
more (a local array of device pointers, as `[2 x i16 addrspace(1)*]`): one per line, `source<TAB>function<TAB>cast
with its values renamed %v<TAB>count`, the count per target. A cast not in it, or more of one than it allows, fails;
an entry with fewer than it allows is reported, for the list to shrink."""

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
    p.add_argument("--allow")
    p.add_argument("dirs", nargs="+")
    a = p.parse_args()
    allowed = {}
    if a.allow:
        for line in open(a.allow):
            if line.strip() and not line.startswith("#"):
                src, function, cast, count = line.rstrip("\n").split("\t")
                allowed[(src, function, cast)] = int(count)
    bad, slack = [], set(allowed)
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
                for (function, cast), n in casts(ir).items():
                    key = (src, function, cast)
                    limit = allowed.get(key, 0)
                    if n > limit:
                        bad.append(f"{target}\t{src}\t{function}\t{cast}\t{n} (allowed {limit})")
                    elif n == limit:
                        slack.discard(key)
    for b in bad:
        print("NEW", b)
    for s in sorted(slack):
        print("FEWER (shrink the allowlist)", "\t".join(s))
    print(f"{len(bad)} new; {len(slack)} allowlist entries with fewer")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
