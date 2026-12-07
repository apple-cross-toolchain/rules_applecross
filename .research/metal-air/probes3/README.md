# Probes of 2026-12-07 (Xcode 27.2, Metal Toolchain 27B47, `metal -c -target air64-apple-ios17.0 -ffast-math`)

What each probe established (rules in `tools/apple_tools/crates/metal`, commit "compile today's llama.cpp and MLX"):

- q1_frexp, q6_more, q7_more: frexp is a convergent library call named after its types
  (`___metal_frexp_float_pthreadint32`, `_half_`, `_v2float_pthreadv2int32`, `_v3float_`, `_v4float_`, `_v4half_`);
  ldexp is `air.fast_ldexp.f32`/`.v4f32` for float and `air.ldexp.f16` for half; nextafter `air.nextafter.f32`/`.f16`;
  sincos `air.fast_sincos.f32(float, float* nocapture writeonly)`; modf is fast_trunc, a non-fast subtraction, and the
  sign of x with zero for an infinite x; precise::divide and fast::divide are both a division.
- q2_fastmacro, q2b_values: `__METAL_MAYBE_FAST_MATH__` = 0, `__METAL_FAST_MATH__` = 0, `__METAL_PRECISE_MATH__` = 3
  (all defined, `__FAST_MATH__` too); `__metal_sin(x, 0)` is `air.fast_sin.f32`, `(x, 3)` is `air.sin.f32`.
- q3_user: `[[user(name)]]` fields are keyed `user(name)` in air.vertex_output and air.fragment_input; the others
  `generated(<len><name><mangled type>)`; a half3 conversion's declaration sits after the first function using it.
- q4_namespace: entry points in a namespace are named `"petal::scale"` (quoted), their function constants
  `_ZN5petalL9has_alphaE` initialised `undef`, listed as `petal::has_alpha` in the metallib's CNST block.
- q5_ctors, q8–q12: a `constant` global of matrix type (float3x3, half3x3, float2x2, float4x4) leaves an empty
  `@llvm.global_ctors` after the globals and the function reading it `readonly`; a float3, a float array and a struct
  don't. q12 (float4x4(1.0)) is not compiled by ours yet.
- The bitcode of q1 differed from ours only in the lifetime intrinsics' attribute group: Xcode's carries kind 70
  (mustprogress), which LLVM 15's llvm-as re-derives away.

Reference .air/.metallib files and the corpus harness live outside the repository (the research notes of the
Apple Cross session, metal-refs/).
