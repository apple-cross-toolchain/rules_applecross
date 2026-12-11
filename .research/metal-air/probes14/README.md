# Probes of 2026-12-11, batch 14: min/max calls' attributes after inlining; power-of-two divisors (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target air64-apple-ios17.0-simulator -ffast-math` in the juicebox container. Black-box:
only the compiled output was read (its IR through our llvm-dis).

## q35: where a min becomes llvm.umin, with or without { nounwind }

    red<uchar, Mn<uchar>> (functor's ?: inlined)    tail call i8 @llvm.umin.i8(...) #4   #4 = { nounwind }
    ?: directly in the kernel                          tail call i8 @llvm.umin.i8(...)      (none)
    plain_min (inline function's ?:)                   tail call i8 @llvm.umin.i8(...) #4
    ai_min (METAL_FUNC, always_inline)                 tail call i8 @llvm.umin.i8(...)      (none)
    ni_min (noinline): inside it                       tail call i8 @llvm.umin.i8(...)      (none); its call site #5 = { nobuiltin "no-builtins" }
    metal::min                                         tail call i8 @air.min.u.i8(...) #6   #6 = { nounwind readnone willreturn }

A umin made in a callee before the inliner inlines it through a nounwind call site is marked nounwind (LLVM 15
doesn't mark calls already nounwind by their callee; the older inliner did). Ours (bf16.7) had no attribute on any.

## q36: x % k, by the way k is known a power of two

    a_rec: k = 2, 4, 8, ... (a loop's shl)    urem kept
    b_phi: k a phi of 4 and 16                and (mask)
    c_shl: k = 1u << n                        and (mask)
    d_sel: k a select of 4 and 16             and (mask)

Ours (bf16.7) made a mask of a_rec too: LLVM 15's isPowerOfTwoRecurrence, which Xcode's ValueTracking hasn't.
