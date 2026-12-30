"""Xcode's own run-to-run variations are equivalent; any other change isn't."""

import os
import re
import struct
import tempfile
import unittest

from python.runfiles import runfiles
from xcode_equivalence import _appearance_blocks, _bom, differences, equivalent

RUNFILES = runfiles.Create()


def read(name):
    with open(RUNFILES.Rlocation("rules_applecross/tests/xcode_equivalence/data/" + name), "rb") as f:
        return f.read()


class AssetsCarTest(unittest.TestCase):

    def setUp(self):
        self.first, self.second = read("Assets.1.car"), read("Assets.2.car")

    def test_two_xcode_runs_are_equivalent(self):
        self.assertNotEqual(self.first, self.second)
        self.assertTrue(equivalent("App.app/Assets.car", self.first, self.second))

    def test_any_changed_byte_is_not(self):
        blocks, variables, _ = _bom(self.second)
        leaf, owned, _ = _appearance_blocks(self.second, blocks, variables)
        # Every byte of the appearance blocks and the leaf, and a stride
        # through the rest of the file.
        positions = set(range(0, len(self.second), 97))
        for i in owned | {leaf}:
            at, length = blocks[i]
            positions |= set(range(at, at + length))
        for at in sorted(positions):
            changed = bytearray(self.second)
            changed[at] ^= 1
            self.assertFalse(equivalent("App.app/Assets.car", self.first, bytes(changed)), at)

    def test_a_software_image_encoder_is_equivalent(self):
        # The same catalog compiled on a machine without a hardware image
        # encoder: only the flag in EXTENDED_METADATA differs.
        self.assertIn(b"[IR-120(hw)]", self.second)
        sw = self.second.replace(b"[IR-120(hw)]", b"[IR-120(sw)]")
        self.assertTrue(equivalent("App.app/Assets.car", self.first, sw))
        self.assertTrue(equivalent("App.app/Assets.car", sw, self.first))

    def test_another_encoder_flag_is_not(self):
        for flag in (b"[IR-120(xw)]", b"[IR-121(hw)]"):
            changed = self.second.replace(b"[IR-120(hw)]", flag)
            self.assertFalse(equivalent("App.app/Assets.car", self.first, changed), flag)

    def test_swapped_appearance_ids_are_not(self):
        blocks, variables, _ = _bom(self.second)
        _, _, entries = _appearance_blocks(self.second, blocks, variables)
        self.assertEqual([name for name, _ in entries], [b"UIAppearanceAny", b"UIAppearanceDark"])
        # The two ids, exchanged in place.
        changed = bytearray(self.second)
        values = []
        leaf = struct.unpack_from(">I", self.second, blocks[variables[b"APPEARANCEKEYS"]][0] + 8)[0]
        for k in range(2):
            value = struct.unpack_from(">I", self.second, blocks[leaf][0] + 12 + 8 * k)[0]
            values.append(blocks[value])
        (a, n), (b, _) = values
        changed[a:a + n], changed[b:b + n] = self.second[b:b + n], self.second[a:a + n]
        self.assertFalse(equivalent("App.app/Assets.car", self.first, bytes(changed)))


class CoremldataTest(unittest.TestCase):
    """coremlc writes the maps of a specification it copies (a categorical
    mapping's, a custom model's parameters) and a model's user-defined
    metadata (here in a k-nearest neighbors archive) in a random order."""

    def test_two_xcode_runs_are_equivalent(self):
        for name in ("CatMany", "Custom", "Knn"):
            first, second = read(name + ".1.coremldata.bin"), read(name + ".2.coremldata.bin")
            self.assertNotEqual(first, second, name)
            self.assertTrue(equivalent("M.mlmodelc/coremldata.bin", first, second), name)

    def test_any_changed_byte_is_not(self):
        for name in ("CatMany", "Custom", "Knn"):
            first, second = read(name + ".1.coremldata.bin"), read(name + ".2.coremldata.bin")
            for at in range(len(second)):
                changed = bytearray(second)
                changed[at] ^= 1
                self.assertFalse(equivalent("M.mlmodelc/coremldata.bin", first, bytes(changed)), (name, at))


class DoccJsonTest(unittest.TestCase):
    """docc writes a DocC archive's JSON objects' keys in a random order
    (a page of Xcode 27.2's archive of a small module, twice)."""

    PATH = "G.doccarchive/data/documentation/greeter/greeter.json"

    def test_two_xcode_runs_are_equivalent(self):
        first, second = read("greeter.1.json"), read("greeter.2.json")
        self.assertNotEqual(first, second)
        self.assertTrue(equivalent(self.PATH, first, second))

    def test_a_changed_value_is_not(self):
        first, second = read("greeter.1.json"), read("greeter.2.json")
        changed = second.replace(b"Greets people by name.", b"Greets people by mane.")
        self.assertNotEqual(changed, second)
        self.assertFalse(equivalent(self.PATH, first, changed))

    def test_outside_an_archive_order_counts(self):
        first, second = read("greeter.1.json"), read("greeter.2.json")
        self.assertFalse(equivalent("data/greeter.json", first, second))


class NibTest(unittest.TestCase):
    """ibtool gives a Mac storyboard's window controller a new UUID each run
    (data/Window.storyboard, compiled twice for macOS 14): in its nib and in
    the storyboard's Info.plist."""

    NIB = "W.storyboardc/NSWindowController-wnc-aa-bbb.nib"
    PLIST = "W.storyboardc/Info.plist"
    UUID = re.compile(rb"[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}")

    def test_two_xcode_runs_are_equivalent(self):
        for path, name in ((self.NIB, "WindowController.%d.nib"), (self.PLIST, "Window.%d.plist")):
            first, second = read(name % 1), read(name % 2)
            self.assertNotEqual(first, second, name)
            self.assertTrue(equivalent(path, first, second), name)

    def test_any_changed_byte_but_the_uuids_is_not(self):
        for path, name in ((self.NIB, "WindowController.%d.nib"), (self.PLIST, "Window.%d.plist")):
            first, second = read(name % 1), read(name % 2)
            uuids = {i for m in self.UUID.finditer(second) for i in range(m.start(), m.end())}
            for at in range(len(second)):
                if at in uuids:
                    continue
                changed = bytearray(second)
                changed[at] ^= 1
                self.assertFalse(equivalent(path, first, bytes(changed)), (name, at))

    def test_one_uuid_for_two_is_not(self):
        first, second = read("WindowController.1.nib"), read("WindowController.2.nib")
        found = self.UUID.findall(second)
        self.assertEqual(len(set(found)), 2)
        # The window controller's UUID and its class swapper's made one.
        self.assertFalse(equivalent(self.NIB, first, second.replace(found[1], found[0])))

    def test_outside_a_storyboard_uuids_count(self):
        first, second = read("Window.1.plist"), read("Window.2.plist")
        self.assertFalse(equivalent("Info.plist", first, second))


class LinksTest(unittest.TestCase):
    """A framework's versions are links to folders, and its binary beside them one to a file."""

    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = scratch.name

    def framework(self, name, links):
        for version in "AB":
            os.makedirs(os.path.join(self.root, name, "Versions", version))
            with open(os.path.join(self.root, name, "Versions", version, "F"), "wb") as f:
                f.write(b"binary")
        for path, to in links.items():
            os.symlink(to, os.path.join(self.root, name, path))
        return os.path.join(self.root, name)

    def test_the_same_links_are_equivalent(self):
        links = {"Versions/Current": "A", "F": "Versions/Current/F"}
        self.assertEqual(differences(self.framework("xcode", links), self.framework("ours", links)), [])

    def test_a_missing_link_is_not(self):
        xcode, ours = self.framework("xcode", {"Versions/Current": "A"}), self.framework("ours", {})
        self.assertEqual(differences(xcode, ours), ["only in %s: Versions/Current" % xcode])
        self.assertEqual(differences(ours, xcode), ["only in %s: Versions/Current" % xcode])

    def test_a_link_that_leads_elsewhere_is_not(self):
        xcode = self.framework("xcode", {"Versions/Current": "A", "F": "Versions/Current/F"})
        ours = self.framework("ours", {"Versions/Current": "B", "F": "Versions/A/F"})
        self.assertEqual(differences(xcode, ours), ["different: F", "different: Versions/Current"])

    def test_a_link_to_nothing_is_compared_as_one(self):
        xcode = self.framework("xcode", {"F": "gone"})
        self.assertEqual(differences(xcode, self.framework("ours", {"F": "gone"})), [])
        self.assertEqual(differences(xcode, self.framework("other", {"F": "lost"})), ["different: F"])

    def test_a_copy_is_not_a_link(self):
        xcode, ours = self.framework("xcode", {"F": "Versions/A/F"}), self.framework("ours", {})
        with open(os.path.join(ours, "F"), "wb") as f:
            f.write(b"binary")
        self.assertEqual(differences(xcode, ours), ["different: F"])

    def test_a_link_out_of_the_directory_stands_for_its_file(self):
        # as Bazel lays out an action's inputs
        xcode, stored = self.framework("xcode", {}), self.framework("stored", {})
        os.makedirs(os.path.join(self.root, "ours", "Versions", "B"))
        os.symlink(os.path.join(stored, "Versions", "A"), os.path.join(self.root, "ours", "Versions", "A"))
        os.symlink(os.path.join(stored, "Versions", "B", "F"), os.path.join(self.root, "ours", "Versions", "B", "F"))
        self.assertEqual(differences(xcode, os.path.join(self.root, "ours")), [])


if __name__ == "__main__":
    unittest.main()
