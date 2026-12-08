#!/bin/bash
# check.sh CLANG: msl-semantics.patch's rules, with -fmsl-semantics and without it (ordinary C++, which the
# patch leaves unchanged), by clang's -verify; and the IR of explicit half/bfloat casts. build.sh runs it.
set -euo pipefail
clang=${1:?usage: check.sh CLANG}
here=$(cd "$(dirname "$0")" && pwd)
cc1=("$clang" -cc1 -triple spir64 -std=c++17)
"${cc1[@]}" -fsyntax-only -fmsl-semantics -verify=msl "$here/msl-semantics.cpp"
"${cc1[@]}" -fsyntax-only -verify=cxx "$here/msl-semantics.cpp"
# each cast is one call to the marker metal lowers to air.convert, never an fpext/fptrunc between the two
ir=$("${cc1[@]}" -fmsl-semantics -emit-llvm -o - "$here/msl-casts.cpp")
n_h2b=$(printf '%s\n' "$ir" | grep -c 'call bfloat @__msl_f16_to_bf16(half ' || true)
n_b2h=$(printf '%s\n' "$ir" | grep -c 'call half @__msl_bf16_to_f16(bfloat ' || true)
if [ "$n_h2b" != 3 ] || [ "$n_b2h" != 2 ] || printf '%s\n' "$ir" | grep -qE 'fp(ext|trunc) (half|bfloat) .* to (half|bfloat)'; then
  echo "check.sh: half/bfloat casts: $n_h2b f16_to_bf16 (want 3), $n_b2h bf16_to_f16 (want 2)" >&2
  printf '%s\n' "$ir" >&2
  exit 1
fi
echo "check.sh: ok"
