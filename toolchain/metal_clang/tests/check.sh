#!/bin/bash
# check.sh CLANG: msl-semantics.patch's rules, with -fmsl-semantics and without it (ordinary C++, which the
# patch leaves unchanged), by clang's -verify; the IR of explicit half/bfloat casts; and, with the opt next to
# CLANG, llvm-mem-intrinsic-attrs.patch's remade calls, llvm-gep-reassociate-inbounds.patch's reassociated GEPs and
# llvm-air-address-space-aa.patch's disjoint address spaces.
# build.sh runs it.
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
# the calls infer-address-spaces remakes keep their attributes, metadata and tail-call kind (group numbers aside)
opt="$(dirname "$clang")/opt"
ll=$("$opt" -S -passes=infer-address-spaces -assume-default-is-flat-addrspace "$here/infer-mem-attrs.ll" | sed -E 's/ #[0-9]+/ #N/')
for want in '  tail call void @llvm.memcpy.p3i8.p1i8.i64(i8 addrspace(3)* noundef align 4 dereferenceable(16) %l, i8 addrspace(1)* noundef align 4 dereferenceable(16) %g, i64 16, i1 false) #N, !tbaa.struct !0, !home !2' \
    '  call void @llvm.memmove.p3i8.p1i8.i64(i8 addrspace(3)* align 4 %l, i8 addrspace(1)* align 4 %g, i64 16, i1 false) #N, !home !2' \
    '  call void @llvm.memset.p3i8.i64(i8 addrspace(3)* align 4 %l, i8 0, i64 16, i1 false) #N, !home !2'; do
  if ! printf '%s\n' "$ll" | grep -qxF "$want"; then
    echo "check.sh: infer-address-spaces: no line $want" >&2
    printf '%s\n' "$ll" >&2
    exit 1
  fi
done
# a reassociated GEP chain: inbounds with the option, LLVM's rule (not inbounds: an offset of unknown sign) without
for mode in on off; do
  flag=(); [ "$mode" = on ] && flag=(-instcombine-reassociated-gep-inbounds)
  # (bash 3.2, macOS's: an empty array is unbound under set -u unless expanded so)
  ll=$("$opt" -S ${flag[@]+"${flag[@]}"} -passes='require<loops>,instcombine' "$here/gep-reassociate-inbounds.ll")
  n=$(printf '%s\n' "$ll" | grep -c 'getelementptr inbounds float' || true)
  m=$(printf '%s\n' "$ll" | grep -c 'getelementptr float' || true)
  if { [ "$mode" = on ] && [ "$n$m" != 20 ]; } || { [ "$mode" = off ] && [ "$n$m" != 02 ]; }; then
    echo "check.sh: reassociated GEPs ($mode): $n inbounds, $m not" >&2
    printf '%s\n' "$ll" >&2
    exit 1
  fi
done
# AIR's address spaces as disjoint memories, where certain: each function's float loads after GVN, with the option and
# without it (an alloca against an argument is LLVM's own rule)
want="dev_alloca=1/1 dev_thread=1/2 dev_tg=1/2 const_dev=1/2 flat_dev_thread=1/2 dev_dev=2/2 dev_flat=2/2 dev_generic=2/2 thread_loaded=2/2"
for mode in on off; do
  flag=(); [ "$mode" = on ] && flag=(-air-address-space-aa)
  ll=$("$opt" -S ${flag[@]+"${flag[@]}"} -passes=gvn "$here/air-address-space-aa.ll")
  for w in $want; do
    f=${w%=*}; n=${w#*=}; if [ "$mode" = on ]; then n=${n%/*}; else n=${n#*/}; fi
    got=$(printf '%s\n' "$ll" | awk -v f="@$f(" 'index($0, "define") == 1 && index($0, f) { on = 1 } on && / = load float, / { n++ } on && /^}/ { on = 0 } END { print n + 0 }')
    if [ "$got" != "$n" ]; then
      echo "check.sh: air-address-space-aa ($mode): @$f has $got loads, want $n" >&2
      printf '%s\n' "$ll" >&2
      exit 1
    fi
  done
done
echo "check.sh: ok"
