# Probes of 2026-12-09, batch 9: bool locals and a bool loop (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target air64-apple-ios17.0 -ffast-math`, at -O2 (the default) and -O0. Black-box
provenance: what Xcode emits for these inputs. The outputs live outside the repository (metal-refs/probes9-refs).
No disassembly of Apple's compiler.

## q28a: a bool raised to a bool power by squaring (MLX's integral Power with T = bool)
At -O0 Xcode's front end gives bool locals as ours does: `alloca i8`, `zext`/`trunc` around each use, the shift
`ashr i32 %x, 1`. At -O2 Xcode keeps a single-block loop (`phi i1 [%exp, %entry], [false, %loop]`) where
LLVM 15.0.6's O2 pipeline folds the loop away (with `-rotation-max-header-size=0` it keeps an unrotated two-block
loop instead). So the difference is the optimiser's, not the front end's.

## q28b: bool locals and a bool loop variable in the kernel itself
For comparison with q28a: the same at -O0, and Xcode's -O2 result.
