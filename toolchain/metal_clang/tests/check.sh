#!/bin/bash
# check.sh CLANG: msl-semantics.patch's and msl-vector-conditional.patch's rules and msl-bool-vectors.patch's bool vectors, with -fmsl-semantics and without it (ordinary C++, which the
# patch leaves unchanged), by clang's -verify; the IR of explicit half/bfloat casts; and, with the opt next to
# CLANG, llvm-mem-intrinsic-attrs.patch's remade calls, llvm-gep-reassociate-inbounds.patch's reassociated GEPs,
# llvm-air-address-space-aa.patch's disjoint address spaces, llvm-inline-nounwind-every-call.patch's inlined calls and
# llvm-no-pow2-recurrence.patch's urems and llvm-icmp-invert-one-use.patch's compares and llvm-fmul-no-distribute.patch's multiplies and
# llvm-keep-inf-compare.patch's compares.
# build.sh runs it.
set -euo pipefail
clang=${1:?usage: check.sh CLANG}
here=$(cd "$(dirname "$0")" && pwd)
cc1=("$clang" -cc1 -triple spir64 -std=c++17)
"${cc1[@]}" -fsyntax-only -fmsl-semantics -verify=msl "$here/msl-semantics.cpp"
"${cc1[@]}" -fsyntax-only -verify=cxx "$here/msl-semantics.cpp"
# a conditional of a packed vector (a class) and a vector
"${cc1[@]}" -fsyntax-only -fmsl-semantics -verify=msl "$here/msl-vector-conditional.cpp"
"${cc1[@]}" -fsyntax-only -verify=cxx "$here/msl-vector-conditional.cpp"
# each cast is one call to the marker metal lowers to air.convert, never an fpext/fptrunc between the two
ir=$("${cc1[@]}" -fmsl-semantics -emit-llvm -o - "$here/msl-casts.cpp")
n_h2b=$(printf '%s\n' "$ir" | grep -c 'call bfloat @__msl_f16_to_bf16(half ' || true)
n_b2h=$(printf '%s\n' "$ir" | grep -c 'call half @__msl_bf16_to_f16(bfloat ' || true)
if [ "$n_h2b" != 3 ] || [ "$n_b2h" != 2 ] || printf '%s\n' "$ir" | grep -qE 'fp(ext|trunc) (half|bfloat) .* to (half|bfloat)'; then
  echo "check.sh: half/bfloat casts: $n_h2b f16_to_bf16 (want 3), $n_b2h bf16_to_f16 (want 2)" >&2
  printf '%s\n' "$ir" >&2
  exit 1
fi
# msl-bool-vectors.patch: sizes, types and diagnostics in both modes, and the IR of bool vectors with the flag
"${cc1[@]}" -fsyntax-only -fmsl-semantics -DMSL -verify=msl "$here/msl-bool-vectors.cpp"
"${cc1[@]}" -fsyntax-only -verify=cxx "$here/msl-bool-vectors.cpp"
ir=$("${cc1[@]}" -fmsl-semantics -DMSL -no-opaque-pointers -O1 -disable-llvm-passes -emit-llvm -o - "$here/msl-bool-vectors.cpp" | "$(dirname "$clang")/opt" -S -passes=sroa,instcombine)
fn() { printf '%s\n' "$ir" | awk -v f="@$1(" 'index($0, "define") == 1 && index($0, f) { on = 1 } on { print } on && /^}/ { on = 0 }'; }
want() {  # want FUNCTION LINE...: each line in the function's body, in order
  local f=$1 body; shift; body=$(fn "$f" | sed -E 's/, !tbaa.*//')
  for w in "$@"; do
    if ! printf '%s\n' "$body" | grep -qF -- "$w"; then
      echo "check.sh: msl-bool-vectors: @$f has no $w" >&2; printf '%s\n' "$body" >&2; exit 1
    fi
  done
}
want _Z3cmpDv4_fS_ 'fcmp ogt <4 x float> %x, %y' 'ret <4 x i1>'
want _Z5load4PKDv4_b 'load <4 x i8>, <4 x i8>* %p, align 4' 'trunc <4 x i8> %0 to <4 x i1>'
want _Z6store4PDv4_bS_ 'zext <4 x i1> %b to <4 x i8>' 'store <4 x i8>'
want _Z5load3PKDv3_b 'load <4 x i8>' 'shufflevector <4 x i8>' 'trunc <3 x i8>'
want _Z8set_lanePDv4_bb 'trunc <4 x i8> %0 to <4 x i1>' 'insertelement <4 x i1>' 'zext <4 x i1>' 'store <4 x i8>'
want _Z7swizzlePKDv4_b 'shufflevector <4 x i1> %tobool, <4 x i1> poison, <2 x i32> <i32 3, i32 0>'
want _Z14rvalue_swizzleDv4_bS_ 'and <4 x i1> %a, %b' 'shufflevector <4 x i1> %0, <4 x i1> poison, <2 x i32> <i32 2, i32 1>'
want _Z9subscriptDv4_bi 'extractelement <4 x i1> %a, i32 %i'
want _Z13mem_subscriptPKDv4_bi 'load <4 x i8>, <4 x i8>* %p' 'extractelement <4 x i8> %0, i32 %i'
want _Z13set_subscriptPDv4_bib 'trunc <4 x i8> %0 to <4 x i1>' 'insertelement <4 x i1> %tobool1, i1 %v, i32 %i' 'zext <4 x i1>' 'store <4 x i8>'
want _Z6selectDv4_bDv4_fS0_ 'select <4 x i1> %c, <4 x float> %b, <4 x float> %a'
# without the flag, clang's own forms: a bit per lane in memory, an integer mask from a comparison
ir=$("${cc1[@]}" -DCXX_IR -no-opaque-pointers -O1 -disable-llvm-passes -emit-llvm -o - "$here/msl-bool-vectors.cpp" | "$(dirname "$clang")/opt" -S -passes=sroa,instcombine)
want _Z9cxx_load4PKDv4_b 'load <8 x i1>' 'shufflevector <8 x i1>'
want _Z7cxx_cmpDv4_fS_ 'fcmp ogt <4 x float> %x, %y' 'sext <4 x i1> %cmp to <4 x i32>'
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
# an intrinsic call inlined through a nounwind call site: nounwind with the option (a call-site attribute group),
# none without it
for mode in on off; do
  flag=(); [ "$mode" = on ] && flag=(-inline-nounwind-every-call)
  ll=$("$opt" -S ${flag[@]+"${flag[@]}"} -passes=inline "$here/inline-nounwind.ll")
  marked=$(printf '%s\n' "$ll" | awk 'index($0, "define i8 @k(") == 1 { on = 1 } on && /call i8 @llvm\.umin\.i8\(i8 %a, i8 %b\) #[0-9]+$/ { n++ } on && /^}/ { on = 0 } END { print n + 0 }')
  if { [ "$mode" = on ] && [ "$marked" != 1 ]; } || { [ "$mode" = off ] && [ "$marked" != 0 ]; }; then
    echo "check.sh: inline-nounwind-every-call ($mode): $marked marked umin calls in @k" >&2
    printf '%s\n' "$ll" >&2
    exit 1
  fi
done
# a power-of-two recurrence as a divisor: a urem with the option, a mask without it
for mode in on off; do
  flag=(); [ "$mode" = on ] && flag=(-value-tracking-no-pow2-recurrence)
  ll=$("$opt" -S ${flag[@]+"${flag[@]}"} -passes=instcombine "$here/no-pow2-recurrence.ll")
  u=$(printf '%s\n' "$ll" | grep -c ' = urem i32 %x, %k' || true)
  if { [ "$mode" = on ] && [ "$u" != 1 ]; } || { [ "$mode" = off ] && [ "$u" != 0 ]; }; then
    echo "check.sh: value-tracking-no-pow2-recurrence ($mode): $u urems" >&2
    printf '%s\n' "$ll" >&2
    exit 1
  fi
done
# a non-canonical compare with two uses: kept sge with the option, inverted to slt without it; one with one use is
# inverted either way
for mode in on off; do
  flag=(); [ "$mode" = on ] && flag=(-instcombine-icmp-invert-one-use)
  ll=$("$opt" -S ${flag[@]+"${flag[@]}"} -passes=instcombine "$here/icmp-invert-one-use.ll")
  two=$(printf '%s\n' "$ll" | grep -oE 'icmp (sge|slt) i32 %a, %b' || true)
  one=$(printf '%s\n' "$ll" | grep -cE 'icmp sgt i32 %a, %b' || true)
  if { [ "$mode" = on ] && [ "$two" != 'icmp sge i32 %a, %b' ]; } || { [ "$mode" = off ] && [ "$two" != 'icmp slt i32 %a, %b' ]; } || [ "$one" != 1 ]; then
    echo "check.sh: instcombine-icmp-invert-one-use ($mode): two uses: ${two:-none}; one use inverted: $one" >&2
    printf '%s\n' "$ll" >&2
    exit 1
  fi
done
# a constant multiply of an add or subtract with a constant: kept as written with the option, distributed without it
for mode in on off; do
  flag=(); [ "$mode" = on ] && flag=(-instcombine-fmul-no-distribute)
  ll=$("$opt" -S ${flag[@]+"${flag[@]}"} -passes=instcombine "$here/fmul-no-distribute.ll")
  kept=$(printf '%s\n' "$ll" | grep -cE '%m = fmul fast float %[as], ' || true)
  if { [ "$mode" = on ] && [ "$kept" != 2 ]; } || { [ "$mode" = off ] && [ "$kept" != 0 ]; }; then
    echo "check.sh: instcombine-fmul-no-distribute ($mode): $kept multiplies kept" >&2
    printf '%s\n' "$ll" >&2
    exit 1
  fi
done
# an equality compare of a computed value with an infinity: kept with the option, folded without it; one no value passes
# folds either way
for mode in on off; do
  flag=(); [ "$mode" = on ] && flag=(-instsimplify-keep-inf-compare)
  ll=$("$opt" -S ${flag[@]+"${flag[@]}"} -passes=instsimplify "$here/keep-inf-compare.ll")
  kept=$(printf '%s\n' "$ll" | grep -cE '%c = fcmp fast (oeq|une) ' || true)
  never=$(printf '%s\n' "$ll" | grep -c 'fcmp ogt' || true)
  if { [ "$mode" = on ] && [ "$kept" != 2 ]; } || { [ "$mode" = off ] && [ "$kept" != 0 ]; } || [ "$never" != 0 ]; then
    echo "check.sh: instsimplify-keep-inf-compare ($mode): $kept compares kept" >&2
    printf '%s\n' "$ll" >&2
    exit 1
  fi
done
echo "check.sh: ok"
