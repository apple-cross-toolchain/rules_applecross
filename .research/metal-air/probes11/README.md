# Probes of 2026-12-10, batch 11: loop shapes and the order of a loop header's phi operands (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target <triple> -ffast-math` for air64-apple-ios17.0 and ios17.0-simulator. Black-box
provenance: what Xcode emits for these inputs. The outputs live outside the repository (metal-refs/probes11-refs).
No disassembly of Apple's compiler.

Each loop header's phis list their incoming values preheader-first or latch-first. For q30a, c, d, e, f and q31a,
c, d Xcode's order and LLVM 15.0.6's O2 (rules_applecross's pipeline) agree. They differ only for a loop of
constant trip count whose preheader is an empty merge block, after an if/else (q30b, MLX's cross_entropy) or a lone
if (q31b): Xcode's lists the preheader first. LLVM 15's late SimplifyCFG (after the vectorizer, without
keep-loops) folds that empty preheader into the header, and LoopSimplify then makes a new one whose incoming value
is appended: latch first. With keep-loops on that SimplifyCFG all ten match Xcode's order.
