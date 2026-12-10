# Probes of 2026-12-10, batch 12: simdgroup matrices through thread_elements (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target <triple> -ffast-math` for air64-apple-ios17.0 and ios17.0-simulator. Black-box
provenance: what Xcode emits for these inputs. The outputs live outside the repository (metal-refs/probes12-refs).
No disassembly of Apple's compiler.

MLX's steel mma.h moves 2-element fragments in and out of simdgroup matrices through thread_elements() and
multiplies them with simdgroup_multiply_accumulate in loops. Xcode carries the matrices across iterations as
`phi <64 x float>` values. q32a-e (matrices declared in or before the loop, element writes, a static helper taking
fragments by reference, arrays of fragments in unrolled loops) all keep those phis in ours too; MLX's qmv_mma
kernels didn't, because rules_applecross's simdgroup_multiply_accumulate took its matrices by value (the MSL spec
declares them `thread const` references): the copies' values were folded out of the loop by LLVM 15's
LoopInstSimplify. With the spec's signature the kernel has Xcode's phis.
