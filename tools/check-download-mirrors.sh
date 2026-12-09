#!/bin/bash
# check-download-mirrors.sh: tools/check_download_mirrors.py over this repository's Bazel workspaces and the sources of
# every Bazel module they use (each module's own repository, fetched; not its toolchains). Needs Bazel (or bazelisk:
# $BAZEL) and python3.
set -euo pipefail
bazel=${BAZEL:-$(command -v bazel || command -v bazelisk)}
repo=$(cd "$(dirname "$0")/.." && pwd)
roots=()
for ws in . tools/apple_tools tools/system_tools tools/apple_tools/swiftui_macros; do
  cd "$repo/$ws"
  roots+=("$repo/$ws")
  mods=$("$bazel" mod graph --output=json | python3 -c '
import json, sys
seen = set()
def walk(n):
    if n["key"] not in seen:
        seen.add(n["key"])
        for d in n.get("dependencies", []):
            walk(d)
walk(json.load(sys.stdin))
print(" ".join(sorted({k.split("@")[0] for k in seen} - {"<root>"})))')
  ext="$("$bazel" info output_base)/external"
  for m in $mods; do
    if "$bazel" fetch --repo="@@$m+" >/dev/null 2>&1; then roots+=("$ext/$m+")
    elif "$bazel" fetch --repo="@@$m" >/dev/null 2>&1; then roots+=("$ext/$m")
    else echo "check-download-mirrors: can't fetch module $m's sources (from $ws)" >&2; exit 1; fi
  done
done
exec python3 "$repo/tools/check_download_mirrors.py" "$repo/tools/ubuntu-snapshot-mirror.cfg" "${roots[@]}"
