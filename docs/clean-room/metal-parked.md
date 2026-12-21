# Metal: parked exactness classes

`metal` and `metallib` aim at output byte-identical to Xcode 27.2's. The corpus gate
(GPUImage3, MetalPetal, llama.cpp, MLX and our probes, for iOS 17, the iOS 17 simulator
and macOS 14) counts the functions whose IR is identical to Xcode's. The classes below
are the differences we measured and decided not to fix for now. Each has its size, its
cause as far as it is established, how it was measured, and what would reopen it.

A fix to LLVM's passes goes in only with a measured gain of about 200 functions or
more, under a hidden `opt` option our driver passes (see
[toolchain/metal_clang/README.md](../../toolchain/metal_clang/README.md)); correctness
fixes are exempt.

## Provenance

Everything here was established black-box, from output only:
- Xcode 27.2's `metal` output for the corpus (the gate's references) and for probe
  shaders we wrote, compared with ours;
- counts over that output (a "census"), and runs of the whole corpus with a prototype
  `opt` built from open-source LLVM 15.0.6 with one rule changed.

Reading open-source LLVM is allowed. No Apple code, binaries' contents or disassembly
were used. The prototypes stay on branches that aren't merged.

## Classes

Counts are differing functions summed over the three targets, on main at 27b6770
(metal-clang bf16.10) unless noted.

| Class | Functions | Cause | Measured | Reopens when |
|---|---|---|---|---|
| Phi order | 1,320 (MLX reduce 942, steel_gemm 354; llama.cpp mul_mv 24) | LICM sinks instructions into a split loop exit and puts each new `.lcssa` phi at the block's front; Xcode's phis are the same but in another order | 11 different orders in MLX alone, so no single rule | the loop-pass pipeline is matched (with loop rotation) |
| GEP placement | 885 (MLX) | the same address computations placed in other blocks (hoisted to a merge block in ours, sunk in Xcode's), with a phi reorder | inspected; same pass-placement family as phi order | as phi order |
| Loop shape (`air.is_uniform`) | 1,404 (MLX) | loop rotation: Xcode's loop guard and preheader differ; the `air.is_uniform` call sits where the difference starts | inspected | the loop pipeline is matched |
| Unrotated loops | 784 loops (MLX gemv, gemv_masked; macOS 14) | Xcode's output has every loop rotated. Ours leaves these unrotated because our `uniform<T>`-with-a-plain-`T` operators assert uniformity under `if (__builtin_constant_p(b))`, a branch in the loop header when LoopRotate runs | a branch-free form of that assertion, with `llvm.is.constant` lowered just before the loop passes, rotates all 784 and gives Xcode's guard, but changes 0 functions on the whole corpus: other differences are stacked behind it (2026-12-20) | the stacked differences in gemv are fixed |
| Freeze in loops | MLX reductions, scans, attention | LLVM moves the freeze Metal's front end puts on a shuffled value onto a phi's inputs and through fast adds; Xcode keeps it in place | an `opt` option keeping it (branch `metal-clang-keep-freeze`) works, but LoopRotate still clones the freeze out of single-block loops: under the bar | loop rotation is matched |
| Freeze other uses | 327 (MLX), +81 with a `select` | InstCombine's `freezeOtherUses` redirects a frozen value's other users to the freeze; Xcode sometimes does and sometimes doesn't | skipping it everywhere: MLX +42 (scan +36), llama.cpp −57 (mul_mv −20, gemv −22): a net loss | a condition separating the two cases is found |
| Masked shift order | 306 (MLX fp_quantized, from `fp4.h`'s `ushort((bits & 7) << 9)`) | Xcode gives `(zext x << 9) & 3584`, ours `zext(x & 7) << 9`: InstCombine's `logic(zext X), C → zext(logic X, C)` runs before the shift's fold in ours; Xcode has that fold too (its output never keeps the fold's input) but here folds the shift first | skipping the fold reproduces Xcode's form exactly, but across the corpus it lost MLX 1,614 and llama.cpp 39 before the run was stopped | the order InstCombine visits these in is matched |
| Fast-add operand order | 954 at macOS 14 (MLX quantized 882, fp_quantized 72), all differing in nothing else | in `result[v] += simd_shuffle_down(result[v], k)` on a thread array in a loop, Xcode's Reassociate puts the frozen shuffle second (1,942 adds with a partial sum, 1,194 with a frozen load, 138 with a frozen phi), ours first; straight-line sums already match (probe q57). The front end is not the cause (our freezes sit where Xcode's do), and Reassociate's ranking is the same in LLVM 15 to 19 | an `opt` option making the shuffle call clobber thread memory reproduces the order but leaves two stores Xcode removes (quantized 1,320 → 1,320); a write-only variant removes them but keeps reloads (worse) (2026-12-21) | the loop pipeline is matched (when the array's reloads and stores go) |
| Alloca alignment | 150 (MLX reduce on complex64) | InstCombine turns a `complex_t` temporary (align 4) into `alloca i64, align 8`, and SROA later splits it into floats, the first keeping align 8; Xcode's float allocas are all align 4 (the only alloca difference in the corpus: 432 allocas) | prototypes keeping SROA's computed alignment, and not raising alignment on loads/stores, didn't move it; the raising step wasn't pinned down | under the bar even if fixed; reopened only with a cheap fix |
| `undef` vs `poison` splats | 2,091 contain it (MLX 1,674, llama.cpp 333, MetalPetal 57, GPUImage3 27) | for a vector of one repeated scalar, Xcode's optimizer builds the splat on `undef`, LLVM 15 on `poison` | 36 functions would become identical (all others differ elsewhere too) | re-measured at each re-attribution; fixed when it clears the bar |
| Narrowing `bitcast` | llama.cpp's top class | InstCombine turns `trunc(extractelement)` into `extractelement(bitcast)` | skipping it: +45 (MLX fft), llama.cpp +0 | together with typed local pointers, if both pay off |
| Local pointers | llama.cpp flash attention | a local pointer set to `nullptr` and later to device memory stays generic in ours (branch `metal-local-pointer-spaces`) | +0 alone, +45 with the `bitcast` prototype: the kernels differ in three more ways (16-bit index widening ~690, `!tbaa.struct` on vector loads 333, threadgroup pointer shapes 282) | those classes are fixed too |

## Fixed from this list

- Integer compares with more than one use: Xcode inverts a non-canonical compare only
  when it has one use (`llvm-icmp-invert-one-use.patch`, bf16.10, #608 and #610): +639.
