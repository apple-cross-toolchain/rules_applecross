# Probes of 2026-12-09, batch 8: copies, fills and threadgroup structs (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target <triple> -ffast-math` for air64-apple-ios17.0 and ios17.0-simulator. Black-box
provenance: what Xcode emits for these inputs. The outputs live outside the repository (metal-refs/probes8-refs).
No disassembly of Apple's compiler.

## q27a/b: a zero-initialised local array, in the kernel and in an inlined helper
The memset written in the kernel has no call attributes; the helper's own memset has none either, and its copy
inlined into the kernel is `#N = { nounwind }`. So the mark is the inliner's (a call inlined from a function that
can't unwind), not the front end's.

## q27c/d: a struct copied from device to threadgroup memory, in the kernel and in an inlined helper
The same: the copy in the kernel is unmarked, the inlined one `nounwind`. A threadgroup array of structs is
`zeroinitializer` (as all 422 such variables in the corpus' iOS 17 references; scalar and vector ones are undef).

## q27e: a struct holding a packed_float3, copied through threadgroup memory
The copy from device to threadgroup memory is a `memcpy` (ours was a memmove: LLVM 15 has no alias analysis
that knows device and threadgroup memory are disjoint for spir64), and the scalar loads of the copy's pieces
keep their `!tbaa.struct`.

## q27f: a threadgroup variable in a helper template
Xcode rejects it: "variables in the threadgroup address space cannot be declared in a non-qualified function".
Ours accepted it (a diagnostic still to add).
