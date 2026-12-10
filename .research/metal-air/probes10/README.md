# Probes of 2026-12-10, batch 10: reassociated GEPs keep inbounds (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target <triple> -ffast-math` for air64-apple-ios17.0 and ios17.0-simulator. Black-box
provenance: what Xcode emits for these inputs. The outputs live outside the repository (metal-refs/probes10-refs).
No disassembly of Apple's compiler.

## q29a/c: a loop-variant pointer offset by a loop-invariant one
`p = in + i * n; ... p[a]`, which the optimiser reassociates (the invariant offset first, for LICM). Xcode's
GEPs stay `inbounds` both when `a` is a signed int of unknown sign (q29a) and when it's a uint (q29c); LLVM
15.0.6's (and 16's) InstCombine keeps `inbounds` there only when both offsets are known non-negative, so ours
drop it in both (MLX's depthwise_conv_2d).

## q29b: thread_position_in_threadgroup as a uint3 beside thread_position_in_grid as a uint
Xcode rejects it: "expecting input declarations with either all scalar types or all vector types with the same
number of elements".
