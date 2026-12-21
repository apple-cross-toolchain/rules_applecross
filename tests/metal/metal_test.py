"""The app's default.metallib, as rules_apple builds it off a Mac with relax_metal:
the container Xcode writes (docs: .research/metal-air/FORMAT.md on metal-air-research)."""

import hashlib
import os
import re
import struct
import subprocess
import sys
import unittest
import zipfile

APP = None
LLVM_DIS = None


def tags(data, offset):
    out = {}
    while True:
        name = data[offset : offset + 4].decode()
        offset += 4
        if name == "ENDT":
            return out, offset
        (size,) = struct.unpack_from("<H", data, offset)
        out[name] = data[offset + 2 : offset + 2 + size]
        offset += 2 + size


def parse(data):
    assert data[:4] == b"MTLB"
    header = struct.unpack_from("<6H", data, 4)
    total, flist, _, public, _, _, _, modules, _ = struct.unpack_from("<9Q", data, 16)
    (count,) = struct.unpack_from("<I", data, flist)
    offset, functions = flist + 4, []
    for _ in range(count):
        (size,) = struct.unpack_from("<I", data, offset)
        entry, _ = tags(data, offset + 4)
        pub_offset, _, module_offset = struct.unpack("<3Q", entry["OFFT"])
        pub, _ = tags(data, public + pub_offset + 4)
        (module_size,) = struct.unpack("<Q", entry["MDSZ"])
        module = data[modules + module_offset : modules + module_offset + module_size]
        functions.append(dict(name=entry["NAME"][:-1].decode(), type=entry["TYPE"][0], vers=struct.unpack("<4H", entry["VERS"]),
                              hash=entry["HASH"], module=module, public=pub))
        offset += size
    return header, total, functions


class MetalTest(unittest.TestCase):
    def setUp(self):
        with zipfile.ZipFile(APP) as archive:
            name = next(n for n in archive.namelist() if n.endswith(".app/default.metallib"))
            self.data = archive.read(name)
        self.header, self.total, self.functions = parse(self.data)

    def ir(self, function):
        module = function["module"]
        offset, size = struct.unpack_from("<II", module, 8)  # the bitcode wrapper's
        return subprocess.run([LLVM_DIS, "-o", "-", "-"], input=module[offset : offset + size], capture_output=True, check=True).stdout.decode()

    def test_header(self):
        # iOS family, file version 7, iOS Simulator (0x87), deployment target 17.0
        self.assertEqual(self.header, (1, 2, 7, 0x8700, 17, 0))
        self.assertEqual(self.total, len(self.data))

    def test_functions(self):
        # kernels, then vertex, then fragment functions, as Xcode orders them
        self.assertEqual([(f["name"], f["type"]) for f in self.functions], [("scale", 2), ("fillShared", 2), ("fillLocal", 2), ("packedLanes", 2), ("quadVertex", 0), ("textured", 1)])
        for f in self.functions:
            self.assertEqual(f["vers"], (2, 6, 3, 1))  # AIR 2.6, Metal 3.1 for iOS 17
            self.assertEqual(f["module"][:4], bytes.fromhex("dec0170b"))
            self.assertEqual(f["hash"], hashlib.sha256(f["module"]).digest())

    def test_public_metadata(self):
        quad = next(f for f in self.functions if f["name"] == "quadVertex")
        # both attributes, used, as float2 (MTLDataType 4)
        self.assertEqual(quad["public"]["VATT"], b"\x02\x00position\x00\x00\x80uv\x00\x01\x80")
        self.assertEqual(quad["public"]["VATY"], b"\x02\x00\x04\x04")
        scale = next(f for f in self.functions if f["name"] == "scale")
        # use_square: bool (53), index 0, required
        self.assertEqual(scale["public"]["CNST"], b"\x01\x00use_square\x00\x35\x00\x00\x01")

    def test_compare_with_infinity_stays(self):
        # LLVM 15 removes it under fast math, and with it a shader's guard against overflow (#623)
        lanes = next(f for f in self.functions if f["name"] == "packedLanes")
        self.assertRegex(self.ir(lanes), r"fcmp fast \w+ half %\w+, 0xH7C00")

    def test_no_private_pointer_cast_to_device_or_threadgroup(self):
        # A pointer in no address space (thread memory) cast to device or threadgroup memory reads and writes the
        # wrong memory; Xcode's output has none (nor any of the corpus's references). fillLocal's array once was:
        # fill's two instances, one function in flat codegen, took the threadgroup one's parameter.
        cast = re.compile(r"addrspacecast \(?(?P<src>[^,]*?)\* \S+ to [^,]*? addrspace\((?P<n>[13])\)\*")
        for f in self.functions:
            ir = self.ir(f)
            bad = [line.strip() for line in ir.splitlines() for m in cast.finditer(line) if "addrspace(" not in m.group("src")]
            self.assertEqual(bad, [], f["name"])


if __name__ == "__main__":
    root = os.path.join(os.environ.get("TEST_SRCDIR", ""), os.environ.get("TEST_WORKSPACE", ""))
    APP = os.path.join(root, sys.argv[1])
    LLVM_DIS = os.path.join(root, sys.argv[2])  # (an external repository's rootpath starts with ../)
    unittest.main(argv=sys.argv[:1], verbosity=2)
