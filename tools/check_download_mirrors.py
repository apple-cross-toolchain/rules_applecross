#!/usr/bin/env python3
"""check_download_mirrors.py CFG ROOT...: every file pinned at snapshot.ubuntu.com, snapshot.debian.org,
launchpad.net or musl.libc.org in the text files under the ROOTs (this repository's workspaces and their Bazel modules' sources, as
tools/check-download-mirrors.sh fetches them) has a copy this repository hosts: a rule of CFG
(tools/ubuntu-snapshot-mirror.cfg, Bazel's --downloader_config) rewrites its URL to a GitHub release asset, and that
asset exists. A pin given only as a snapshot's base URL (an apt `uri`, or a URL completed in Starlark) needs its
snapshot's release. Pins listed in tools/download-mirror-exclusions.txt, each with its reason, are skipped. Lists
what's missing and exits 1 if anything is. GITHUB_TOKEN, if set, authenticates the release lookups."""
import json, os, re, sys, urllib.parse, urllib.request

HOSTS = r"(?:snapshot\.ubuntu\.com/ubuntu/\d{8}T\d{6}Z|snapshot\.debian\.org/archive/debian/\d{8}T\d{6}Z|launchpad\.net/ubuntu/\+archive/primary/\+files|musl\.libc\.org/releases)"
PIN = re.compile(r"https?://(" + HOSTS + r"[^\s\"'<>)\],]*)")
FILE = re.compile(r".*/[^/]+\.(?:deb|dsc|tar\.\w+)$|.*/Packages\.(?:xz|gz)$")
ASSET = re.compile(r"github\.com/([^/]+/[^/]+)/releases/download/([^/]+)/(.+)")


def rules(cfg):
    out = []
    for line in open(cfg):
        parts = line.split()
        if len(parts) == 3 and parts[0] == "rewrite":
            out.append((re.compile(parts[1]), re.sub(r"\$(\d)", r"\\\1", parts[2])))
    return out


def rewrite(url, rs):
    """Bazel's UrlRewriter: every rule whose pattern matches the whole URL (no scheme) gives a replacement."""
    return [p.fullmatch(url).expand(r) for p, r in rs if p.fullmatch(url)]


def exclusions(path):
    out = []
    if os.path.exists(path):
        for line in open(path):
            line = line.split("#", 1)[0].strip()
            if line:
                glob, url = line.split()
                out.append((re.compile(re.escape(glob).replace(r"\*", ".*")), re.compile(url)))
    return out


_assets = {}


def assets(repo, tag):
    if (repo, tag) not in _assets:
        req = urllib.request.Request(f"https://api.github.com/repos/{repo}/releases/tags/{tag}", headers={"Accept": "application/vnd.github+json"})
        if os.environ.get("GITHUB_TOKEN"):
            req.add_header("Authorization", "Bearer " + os.environ["GITHUB_TOKEN"])
        try:
            with urllib.request.urlopen(req, timeout=60) as r:
                _assets[(repo, tag)] = {a["name"] for a in json.load(r)["assets"]}
        except urllib.error.HTTPError as e:
            if e.code != 404:
                raise
            _assets[(repo, tag)] = None
    return _assets[(repo, tag)]


def pins(roots):
    for root in roots:
        for d, dirs, files in os.walk(root):
            dirs[:] = [x for x in dirs if x != ".git"]
            for f in files:
                p = os.path.join(d, f)
                try:
                    if os.path.getsize(p) > 20_000_000:
                        continue
                    text = open(p, encoding="utf-8").read()
                except (UnicodeDecodeError, OSError):
                    continue
                for m in PIN.finditer(text):
                    yield os.path.relpath(p, os.path.dirname(root.rstrip("/"))), m.group(1)


def main():
    cfg, roots = sys.argv[1], sys.argv[2:]
    rs = rules(cfg)
    skip = exclusions(os.path.join(os.path.dirname(os.path.abspath(cfg)), "download-mirror-exclusions.txt"))
    missing, checked = [], 0
    for where, url in sorted(set(pins(roots))):
        if any(g.fullmatch(where) and u.search(url) for g, u in skip):
            continue
        checked += 1
        if FILE.fullmatch(url):
            copies = [ASSET.fullmatch(x) for x in rewrite(url, rs)]
            copies = [c for c in copies if c]
            if not copies:
                missing.append(f"{where}: {url}: no rule rewrites it to a copy")
            elif not any((a := assets(c[1], c[2])) is not None and urllib.parse.unquote(c[3]) in a for c in copies):
                missing.append(f"{where}: {url}: no asset at {', '.join('github.com/' + c[1] + '/releases/download/' + c[2] + '/' + c[3] for c in copies)}")
        else:
            # a base URL: its snapshot's (or launchpad's) release, through the rule for a file there
            probe = url.rstrip("/") + ("/x.deb" if "launchpad" in url else "/x.tar.gz" if "musl" in url else "/pool/main/x/x/x_1_all.deb")
            copies = [c for c in (ASSET.fullmatch(x) for x in rewrite(probe, rs)) if c]
            if not copies:
                missing.append(f"{where}: {url}: no rule for files there")
            elif not any(assets(c[1], c[2]) for c in copies):
                missing.append(f"{where}: {url}: no release {', '.join(c[2] for c in copies)}")
    print(f"check_download_mirrors: {checked} pins checked, {len(missing)} without a copy")
    for m in missing:
        print("  " + m)
    sys.exit(1 if missing else 0)


if __name__ == "__main__":
    main()
