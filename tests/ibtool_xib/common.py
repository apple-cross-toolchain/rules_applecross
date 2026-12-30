"""Shared by the xib golden test and its update script: the cases, the
ibtool command rules_apple runs for each, and the digest of its nib."""

import hashlib
import os
import subprocess

HERE = os.path.dirname(os.path.abspath(__file__))


def cases():
    """(case, its xib or storyboard) of each case."""
    for name in sorted(os.listdir(os.path.join(HERE, "cases"))):
        for ext in (".xib", ".storyboard"):
            if name.endswith(ext):
                yield name[:-len(ext)], os.path.join(HERE, "cases", name)


def target(case, system="ios", default="18.0"):
    """The deployment target: iOS 18 (tvOS 17), or the one a case's name ends
    with (`-ios16`, `-tvos16`)."""
    base, _, version = case.rpartition("-" + system)
    return version + ".0" if base and version.isdigit() else default


def compile_xib(tool, xib, out, env=None):
    """Runs `tool` (a command list) on `xib` as rules_apple's compile_xib
    does (on a storyboard, as its compile_storyboard does, into `out`'s
    directory), for an iPhone and iPad app of the case's target, or an
    AppKit one for a Mac app of macOS 14, a WatchKit one for a watch app, a
    tvOS one for a TV app of the case's; returns (status, output)."""
    case = os.path.splitext(os.path.basename(xib))[0]
    output = ["--compilation-directory", os.path.dirname(out)] if xib.endswith(".storyboard") else ["--compile", out]
    # An AppKit document compiles for a Mac app of macOS 14, a WatchKit one
    # for a watch app of watchOS 8.
    with open(xib) as f:
        text = f.read()
    if 'targetRuntime="MacOSX.Cocoa"' in text:
        devices = ["--minimum-deployment-target", "14.0", "--target-device", "mac"]
    elif 'targetRuntime="watchKit"' in text:
        devices = ["--minimum-deployment-target", "8.0", "--target-device", "watch"]
    elif 'targetRuntime="AppleTV"' in text:
        devices = ["--minimum-deployment-target", target(case, "tvos", "17.0"), "--target-device", "tv"]
    else:
        devices = ["--minimum-deployment-target", target(case), "--target-device", "iphone", "--target-device", "ipad"]
    args = tool + output + devices + ["--module", "App", "--output-format", "human-readable-text", xib]
    r = subprocess.run(args, capture_output=True, text=True, env=env)
    return r.returncode, r.stdout + r.stderr


def sha256(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def digest(path):
    """The nib's SHA-256; for a xib deploying before iOS 8, compiled into a
    nib directory for each idiom beside it (`X~iphone.nib/runtime.nib`,
    ...), or a storyboard (`X.storyboardc/...`), a line for each of their
    files, its path and SHA-256, sorted.
    None where there's neither."""
    if os.path.isfile(path):
        return sha256(path)
    parent = os.path.dirname(path)
    lines = []
    for root, _, files in os.walk(parent):
        for name in files:
            full = os.path.join(root, name)
            lines.append("%s %s" % (os.path.relpath(full, parent), sha256(full)))
    return "\n".join(sorted(lines)) or None
