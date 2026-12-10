#!/usr/bin/env python3
"""mirror_sources.py MANIFEST RELEASE DEBS_DIR [SOURCES_DIR]: record in MANIFEST (tools/download-mirror-sources.json)
each .deb in DEBS_DIR that release RELEASE redistributes, with its source package if it's GPL or LGPL, and that source
package's files (from its .dsc in SOURCES_DIR, the source package's files as they go beside it in the release).

A binary counts as GPL or LGPL when its copyright file (usr/share/doc/<package>/copyright) names the GPL, the LGPL or
the AGPL anywhere: broad on purpose, so a package under several licences counts. A binary without its own copyright
file (its documentation a link to another package's) takes its source package's other binaries' answer, and a source
package with no copyright file at all counts. Needs dpkg-deb."""
import glob, io, json, os, re, subprocess, sys, tarfile

GPL = re.compile(r"\b(?:A?L?GPL|GNU (?:Affero |Lesser |Library )?General Public License)", re.I)


def describe(deb):
    out = subprocess.run(["dpkg-deb", "-f", deb, "Package", "Version", "Source"], capture_output=True, text=True, check=True).stdout
    fields = dict(l.split(": ", 1) for l in out.splitlines() if ": " in l)
    m = re.match(r"(\S+)(?: \((.+)\))?", fields.get("Source", fields["Package"]))
    source, version = m.group(1), m.group(2) or fields["Version"]
    text = None
    tar = subprocess.run(["dpkg-deb", "--fsys-tarfile", deb], capture_output=True, check=True).stdout
    with tarfile.open(fileobj=io.BytesIO(tar)) as t:
        for name in (f"./usr/share/doc/{fields['Package']}/copyright", f"usr/share/doc/{fields['Package']}/copyright"):
            try:
                member = t.getmember(name)
            except KeyError:
                continue
            if member.isfile():
                text = t.extractfile(member).read().decode("utf-8", "replace")
    return f"{source} {version}", None if text is None else bool(GPL.search(text))


def dsc_files(path):
    text = open(path, encoding="utf-8", errors="replace").read()
    files = re.findall(r"^ [0-9a-f]{64} \d+ (\S+)$", text.split("Checksums-Sha256:")[1].split("\n\n")[0], re.M)
    return [os.path.basename(path)] + files


def main():
    manifest_path, release, debs_dir = sys.argv[1:4]
    sources_dir = sys.argv[4] if len(sys.argv) > 4 else debs_dir
    manifest = json.load(open(manifest_path)) if os.path.exists(manifest_path) else {"releases": {}, "sources": {}}
    rows = {os.path.basename(d): describe(d) for d in sorted(glob.glob(os.path.join(debs_dir, "*.deb")))}
    known = {}
    for source, gpl in rows.values():
        if gpl is not None:
            known[source] = known.get(source, False) or gpl
    listed = manifest["releases"].setdefault(release, {})
    for deb, (source, gpl) in rows.items():
        gpl = known.get(source, True) if gpl is None else gpl
        listed[deb] = source if gpl else None
        if gpl and source not in manifest["sources"]:
            name, version = source.split(" ")
            dsc = os.path.join(sources_dir, f"{name}_{version.split(':', 1)[-1]}.dsc")
            if not os.path.exists(dsc):
                sys.exit(f"mirror_sources: no {dsc} for {deb}")
            manifest["sources"][source] = dsc_files(dsc)
    manifest["releases"] = dict(sorted(manifest["releases"].items()))
    manifest["sources"] = dict(sorted(manifest["sources"].items()))
    for r in manifest["releases"].values():
        r_sorted = dict(sorted(r.items()))
        r.clear()
        r.update(r_sorted)
    with open(manifest_path, "w") as f:
        json.dump(manifest, f, indent=1)
        f.write("\n")
    n = sum(1 for v in listed.values() if v)
    print(f"mirror_sources: {release}: {len(listed)} binaries, {n} GPL or LGPL")


if __name__ == "__main__":
    main()
