"""Shared by the vector image golden test and its update script: the cases,
the actool command for each platform, and the digest of an output."""

import hashlib
import importlib.util
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "tools"))
from xcode_equivalence import vector_output_digest  # noqa: E402

# actool_icon's tool_env: the Xcode identity our actool is given.
_spec = importlib.util.spec_from_file_location("actool_icon_common", os.path.join(HERE, "..", "actool_icon", "common.py"))
_icon = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_icon)
tool_env = _icon.tool_env

# The colour profiles a PDF is stored again with, the Mac's own: given our
# actool where DEVELOPER_DIR has them. Without the one it needs, a strict run
# refuses a PDF and names it: an SDK archive older than the last of them has no
# generic_rgb.icc.
PROFILES = "Toolchains/XcodeDefault.xctoolchain/usr/share/colorsync"
MISSING = {}
for _file, _name in [("srgb.icc", "sRGB Profile.icc"), ("generic_gray_gamma_2_2.icc", "Generic Gray Gamma 2.2 Profile.icc"),
                     ("generic_rgb.icc", "Generic RGB Profile.icc")]:
    _profile = os.path.join(os.environ.get("DEVELOPER_DIR", ""), PROFILES, _file)
    if os.path.exists(_profile):
        _copy = os.path.join(tool_env(["ours"])["DEVELOPER_DIR"], PROFILES, _file)
        os.makedirs(os.path.dirname(_copy), exist_ok=True)
        os.symlink(os.path.abspath(_profile), _copy)
    else:
        MISSING[_name] = "needs the Mac's colour profile `%s`, which this SDK archive lacks" % _name

# Each platform's arguments, as rules_apple passes them (minimum OS 26).
PLATFORMS = {
    "sim": ["--platform", "iphonesimulator", "--target-device", "iphone", "--target-device", "ipad"],
    "mac": ["--platform", "macosx", "--target-device", "mac"],
    "tv": ["--platform", "appletvsimulator", "--target-device", "tv"],
    "watch": ["--platform", "watchsimulator", "--target-device", "watch"],
    "vision": ["--platform", "xrsimulator", "--target-device", "vision"],
}


def cases():
    """(case, its catalog) of each case."""
    for case in sorted(os.listdir(os.path.join(HERE, "cases"))):
        yield case, os.path.join(HERE, "cases", case, "Assets.xcassets")


def platforms(case):
    """The platforms a case is compiled for: those its platforms.txt names,
    else the simulator and macOS."""
    path = os.path.join(HERE, "cases", case, "platforms.txt")
    if os.path.exists(path):
        with open(path) as f:
            return f.read().split()
    return ["sim", "mac"]


def compile_catalog(tool, catalog, platform, out, env=None):
    """Runs `tool` (a command list) on `catalog`, as rules_apple passes it;
    returns (status, output)."""
    args = tool + ["--compile", out] + PLATFORMS[platform] + [
        "--minimum-deployment-target", "26.0",
        "--output-format", "human-readable-text", "--output-partial-info-plist", os.path.join(out, "partial.plist"), catalog]
    r = subprocess.run(args, capture_output=True, text=True, env=tool_env(tool, env))
    return r.returncode, r.stdout + r.stderr


def exact(out):
    """Every output file's SHA-256, by path within `out`."""
    return digests(out, lambda _, data: hashlib.sha256(data).hexdigest())


def digests(out, digest=vector_output_digest):
    """Every output file's digest, by path within `out`."""
    result = {}
    for directory, _, files in os.walk(out):
        for f in files:
            path = os.path.join(directory, f)
            with open(path, "rb") as fh:
                result[os.path.relpath(path, out)] = digest(path, fh.read())
    return result
