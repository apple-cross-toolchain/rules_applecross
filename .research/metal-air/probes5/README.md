# Probes of 2026-12-08, batch 5: bfloat (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target <triple> -ffast-math` for air64-apple-ios17.0, air64-apple-macos14.0 and
air64-apple-ios26.0 (same declarations on all three), then `metallib`. Black-box provenance: what Xcode
emits for these inputs; the outputs live outside the repository (metal-refs/probes5-refs). No disassembly
of Apple's compiler.

Xcode's own diagnostics on the way (q16's first two versions): `sqrt(bfloat)`, `fma(bfloat, …)` return `float`
("assigning to 'bfloat' from incompatible type 'float'"), and there is no `simd_sum(bfloat)`.

What the IR shows (q16_bfloat, q17_bfloat_struct, AIR 2.6):
- `bfloat` is LLVM's bfloat type throughout: buffers `bfloat addrspace(1)*`, threadgroup `bfloat addrspace(3)*`,
  loads and stores `align 2`, vectors `<2 x bfloat>`, `<4 x bfloat>` (a vector load `align 8`), a local array
  `alloca [4 x bfloat], align 2`, struct fields (`%struct.P = type { bfloat, half, float }`,
  `%struct.Q = type { <4 x bfloat>, bfloat }`), TBAA scalar node `!{!"bfloat", <omnipotent char>, i64 0}` and
  struct nodes naming it (`_ZTS1P` with bfloat at 0, half at 2, float at 4).
- Arithmetic and comparison stay in bfloat: `fadd fast bfloat`, `fadd fast <2 x bfloat>`, `fcmp fast olt bfloat`.
- Scalar conversions with float are instructions: `fpext bfloat %x to float`, `fptrunc float %x to bfloat` (no
  fast flag). Vector conversions are intrinsics: `air.convert.f.v4f32.f.v4bf16(<4 x bfloat>)`,
  `air.convert.f.v4bf16.f.v4f32(<4 x float>)`. Half and integer conversions are intrinsics even for scalars:
  `air.convert.f.bf16.f.f16(half)`, `air.convert.f.f16.f.bf16(bfloat)`, `air.convert.f.bf16.s.i32(i32)`,
  `air.convert.s.i32.f.bf16(bfloat)` (all `tail call fast`, declared readnone like the other conversions).
- Math promotes: `sqrt(bfloat)` is `fpext` → `air.fast_sqrt.f32` → `fptrunc`; `fma` the same through `air.fma.f32`;
  `simd_sum(float(x))` through `air.simd_sum.f32`.
- A constant: `store bfloat 0xR3FC0` for `bfloat(1.5f)` (LLVM's bfloat hex form, the top 16 bits of the float).
- `as_type<bfloat>(ushort)` / `as_type<ushort>(bfloat)`: the pointer is bitcast (`bfloat addrspace(1)*` to
  `i16 addrspace(1)*`) and the value moved as `i16`; `select` chooses between bfloat pointers.
- A mixed kernel (bfloat + half + float) keeps each type: `fpext bfloat`, `fpext half`, `fadd fast float`.
