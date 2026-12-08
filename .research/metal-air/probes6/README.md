# Probes of 2026-12-08, batch 6: atomics, bfloat conversions, braced lists (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target <triple> -ffast-math` (q18, q19, q20, q21 for air64-apple-ios17.0, macos14.0
and ios26.0; q22 and q23 for ios17.0), then `metallib` where it compiled. Black-box provenance: what Xcode
emits, or which diagnostics it gives, for these inputs. The outputs live outside the repository
(metal-refs/probes6-refs). No disassembly of Apple's compiler.

## q18_simd_atomic: atomics and simdgroup functions
- Every atomic is a call with the memory order(s), the scope and a trailing `i1 true`: `air.atomic.*`
  `(ptr, operands, i32 order[, i32 order], i32 scope, i1 true)`, loads `(ptr, i32 order, i32 scope, i1 true)`,
  compare-exchange `(ptr, T* expected, T desired, i32, i32, i32 scope, i1 true)`, for int and float.
- `simd_shuffle_and_fill_up/down(x, fill, delta[, modulo])`: modulo defaults to the simdgroup size
  (`air.get_simdgroup_size.i16`); `simd_any`/`simd_all` take and return i1.

## q19_bf16_conv, q20_bf16_implicit: half and bfloat
- `isnan`/`isinf`/`isfinite`/`signbit` of a bfloat are integer tests of its bits (the pointer bitcast to `i16`,
  `and 0x7fff` then `ugt 0x7f80` / `eq 0x7f80`; `and 0x7f80` then `ne 0x7f80`; `lshr 15`).
- `static_cast<bfloat>(half)`, `static_cast<half>(bfloat)`, `(bfloat)h` and `bfloat4(half4)` all compile, to
  `air.convert.f.bf16.f.f16`, `air.convert.f.f16.f.bf16` and `air.convert.f.v4bf16.f.v4f16`.
- An implicit conversion is an error (q20: "assigning to 'bfloat' from incompatible type 'const device half'").

## q21, q22: a braced list as a vector argument
Accepted (and compiled): a list with exactly as many scalar elements as the vector (a uint3 from uints, a float4
from floats, a bool2 from bools: q21, q22a, q22b, q22n); overloads by width (q22j) and element type (q22k, the
exact match chosen); a constructor and a member function taking vectors (q22q); a scalar parameter from a
one-element list (q22r, with the usual "braces around scalar initializer" warning).
Rejected as "no matching function … cannot convert initializer list argument to 'float4' (vector of 4 'float'
values)": fewer elements (q22d), more (q22e), a vector among the elements (q22f), a nested list (q22g), one
element (q22o), an empty list (q22p). A template parameter isn't deduced from a list (q22l: "couldn't infer
template argument 'T'"). Narrowing is an error once the candidate is chosen: int variable to float (q22c, the
int constants pass), float constants to int (q22h, with a literal-conversion warning on 1.5f), int to uint
(q22i), float to half (q22m).

## q23: isnan of an integer or a bool
Both calls are ambiguous (three candidates), so the stdlib has no isnan for integers.
