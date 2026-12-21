# Our clang for Metal shaders

`relax_metal` compiles MSL to AIR with LLVM 15's clang (the last LLVM with the typed pointers AIR uses).
MSL's `bfloat` needs a 16-bit bfloat type with arithmetic, conversions and constant folding in its own
format; clang 15 has none on spir64. `bf16-spir.patch` backports it from later open-source clang (the
patch's header names the two llvm-project commits; nothing of Apple's).

`msl-semantics.patch` is ours, not a backport: two MSL rules no clang has, under a new cc1 flag,
`-fmsl-semantics`, which `metal` passes (ordinary C++ through this clang is unchanged without it). An
initializer list converts to a vector parameter when it has exactly as many scalar elements as the vector
(MLX's `elem_to_loc_2_nd({N * index.x, index.y, index.z}, ...)`), and half and bfloat convert by explicit
casts. The rules are what Xcode's compiler was observed to accept and reject in black-box probes (the
patch's header cites them); `tests/` checks the probed cases in both modes, and build.sh runs it.

`msl-bool-vectors.patch` is ours as well, a third rule under `-fmsl-semantics`: MSL's bool vectors. Clang 15's bool
vectors keep a bit per lane in memory and have no lanes, swizzles, `&&` or `||`, and its vector comparisons give
integer masks. With the flag a bool vector has a byte per lane in memory (`<N x i8>`, a trunc to `<N x i1>` on load
and a zext on store, as Xcode's AIR has them), lanes, swizzles and the logical operators work, comparisons and
logical operators on vectors give bool vectors, and a bool vector as the condition of `?:` is one `select` (MSL's
`select(a, b, boolN)`). The probes it follows are in the patch's header; `tests/msl-bool-vectors.cpp` checks both
modes and the IR.

`msl-vector-conditional.patch` is ours too, a fourth rule under `-fmsl-semantics`: `c ? packed : vector`, in either
order, is a vector. Our stdlib's packed vectors are classes that convert to and from their vector, for which C++ calls
the conditional ambiguous. `tests/msl-vector-conditional.cpp` checks both modes.

`llvm-mem-intrinsic-attrs.patch` is ours too, for `opt`: when InferAddressSpaces remakes a memcpy, memmove or
memset with its pointers' address spaces, the new call keeps the old one's attributes, metadata and tail-call
kind (LLVM 15 and upstream since keep only the alias metadata). Xcode's front end gives pointers their address
spaces, so its pipeline never remakes such a call; ours does, after inlining, and an inlined copy lost the
`nounwind` Xcode's has. `tests/infer-mem-attrs.ll` checks it.

`llvm-gep-reassociate-inbounds.patch` is ours as well: when InstCombine reassociates a loop-invariant GEP chain, the
new GEPs stay `inbounds` whenever both were, as Apple's Metal compiler keeps them (LLVM keeps them only when both
offsets are known non-negative). Only under a hidden opt option `metal` passes, so other IR keeps LLVM's rule: with
offsets of opposite signs it isn't sound in general, only for AIR, whose consumer is Apple's own pipeline.
`tests/gep-reassociate-inbounds.ll` checks both settings.

`llvm-air-address-space-aa.patch` is ours too: BasicAA takes AIR's address spaces (thread, device, constant,
threadgroup) for disjoint memories, as Apple's Metal compiler does (a store into one space doesn't make it reload a
value from another). Only where a pointer's space is certain: device, constant and threadgroup by type, thread only
for an alloca or a parameter `metal` marks `"air-thread"` (space 0 also holds pointers whose space wasn't
inferred); Metal's generic space 8 aliases anything. Under a hidden opt option `metal` passes, so other IR keeps
LLVM's rules. `tests/air-address-space-aa.ll` checks both settings.

`llvm-inline-nounwind-every-call.patch` and `llvm-no-pow2-recurrence.patch` are ours as well, each under a hidden opt
option `metal` passes. The first has the inliner mark every call it inlines through a nounwind call site nounwind,
intrinsics included, as Apple's Metal compiler does (LLVM 15 skips calls already nounwind). The second keeps
ValueTracking from proving a phi a power of two by its recurrence, which Apple's doesn't (so `x % k` stays a urem).
`tests/inline-nounwind.ll` and `tests/no-pow2-recurrence.ll` check both settings.

`llvm-icmp-invert-one-use.patch` is ours too, under a hidden opt option `metal` passes: InstCombine inverts an
integer compare with a non-canonical predicate (and adjusts its branches and selects) only when it has one use, as
Apple's Metal compiler does; LLVM 15 inverts it whatever its number of uses. `tests/icmp-invert-one-use.ll` checks
both settings.

`llvm-fmul-no-distribute.patch` is ours too, under a hidden opt option `metal` passes: InstCombine doesn't distribute a
constant multiply over an add or subtract with a constant (`(x + c1) * c` stays as written, not `x * c + c1 * c`), as
Apple's Metal compiler doesn't. Under fast math the two round differently, so it changes results, not just bytes.
`tests/fmul-no-distribute.ll` checks both settings.

`llvm-keep-inf-compare.patch` is ours too, under a hidden opt option `metal` passes: InstSimplify doesn't drop
`y == INFINITY` (or `!=`, or with `-INFINITY`) because y comes from fast-math arithmetic, as Apple's Metal compiler
doesn't. Dropping it removes a shader's guard against overflow, so it changes results: MLX's `LogAddExp(inf, inf)` came
out NaN. `tests/keep-inf-compare.ll` checks both settings.

- `build.sh OUT_DIR` builds LLVM 15.0.6's clang with the twelve patches and the LLVM tools `metal` and `metallib`
  run, with no backends, and packs them like LLVM's release archives:
  `clang+llvm-15.0.6-bf16-{x86_64-linux-gnu,aarch64-linux-gnu,arm64-apple-darwin}.tar.xz`.
  It is deterministic on Linux: two builds from scratch on one host give the same archive (checked on
  aarch64: 670 s each on 9 cores, 26 MB). On macOS the binaries are, the archive's member order may not be.
- `.github/workflows/metal-clang.yml` runs it on GitHub's free runners when anything here changes,
  publishes `metal-clang-15.0.6-bf16.N`, and opens a pull request moving the pin
  (`toolchain/metal_llvm.bzl`'s release and `toolchain/metal_clang.sha256`). Other pull requests fetch the
  pinned archives; they never build clang.
- Intel Macs: none (upstream published no LLVM 15.0.6 for them either).
