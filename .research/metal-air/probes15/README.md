# Probes of 2026-12-15, batch 15: selects, conversions to bool, declaration order, pointer fields, shuffled values' freezes (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target air64-apple-ios17.0-simulator -ffast-math` in the juicebox container. Black-box:
only the compiled output was read (its IR through our llvm-dis). Xcode's output was used as pass/fail.

## q40: select on a float (#590)

`metal::select(float, float, bool)` is a `select reassoc nsz arcp contract afn`, and the function's `no-infs-fp-math`
and `no-nans-fp-math` are off, as for `fast::divide`. A half's select and the conditional operator stay a plain
`select fast`.

## q41, q42: a float, half or bfloat taken as a bool (#591)

    float, any context                      air.convert.u.i1.f.f32(float)
    half, under `!` (incl. !!h, if (!h), !h ? :)  air.convert.u.i1.f.f16(half)
    half, any other context                 fpext to float, then air.convert.u.i1.f.f32
    bfloat, any context                     air.convert.u.i1.f.bf16(bfloat)
    h != 0 (a comparison)                   fcmp fast une half (no conversion)

## q43, q44: where a conversion is declared

A conversion's declaration follows the function whose body first emits it, in the front end's emission order:
a plain kernel's in place; an explicit instantiation's in place (it's instantiated where it's written); an inline
helper's or an implicitly instantiated template's after every kernel, as clang emits those bodies at the end of the
translation unit (in order: inline functions referenced first, then instantiations in their queue's order).
Ours places each after its first caller in our flat module, which differs where our stdlib's wrappers or MLX's
helpers (`cast_to<U>`) are emitted later: copy.metal, softmax, logsumexp, cross_entropy, rope (all functions
identical, the module not). Parked: it depends on our wrappers' layering, which Apple's headers may not share.

## q45: a vector as a bool vector (#593)

Any element type: one `air.convert.u.vNi1.{f|s|u}.<source>` to `<N x i1>`, zext to `<N x i8>`, stored as a vector.

## q46: pointer fields and locals (#594)

Struct types carry their pointer fields' address spaces, a template's instances as plain structs
(`%struct.Loader = type { i32, float addrspace(3)*, float addrspace(1)*, float addrspace(2)*, float addrspace(1)* }`),
loaded and stored typed. A local pointer variable whose address is taken is `alloca float addrspace(1)*`, and a
`thread device float *&` parameter is `float addrspace(1)**` (not yet ours: no measured volume in MLX).

## q47: a value a SIMD shuffle moves, in a loop (parked)

    r_float / r_cplx / r_char: shuffle-reduce loops    freeze %phi inside the loop, before the shuffle; adds `fast`
    s_once: one shuffle                                 freeze before the shuffle

Ours (bf16.8): the freeze ends up on the loop's incoming values and on the add's result, and the adds lose nnan and
ninf (`fadd reassoc nsz arcp contract afn`), in ~550 MLX functions' first differences. Two causes, both LLVM 15:

1. InstCombine's visitFreeze folds the freeze into the phi's incoming values / the recurrence and pushes it through
   the add (dropping its poison-generating flags). `llvm-instcombine-keep-freeze-in-place.patch` (a hidden opt flag)
   stops that; flag off is byte-identical to bf16.8 (o2a on reduce.metal's 677k lines), and with it the adds stay
   fast, as Xcode's.
2. o2b's LoopRotate rotates the single-block shuffle loop (its header is also its latch and exiting block) and
   clones the freeze into the preheader and onto the latch's value. Xcode's output keeps it in the loop, so its
   rotation differs here too. Freezing at the front end's point instead (before O2, the wrappers' parameters not
   noundef so inlining keeps it) doesn't change that, and loses r_char's freeze.

Measured alone on the corpus (vs main 00288393 + #596): 0 functions up, 12 down (fp_quantized −3, llama.cpp misc −1,
per target). Parked, no metal-clang release: the class's blocker is loop rotation. The patch, its tests and the
experiment are on the unmerged branch `metal-clang-keep-freeze` (12016c09, 2565e34f).
