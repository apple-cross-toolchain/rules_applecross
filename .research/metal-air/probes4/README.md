# Probes of 2026-12-07, batch 4 (Xcode 27.2, Metal Toolchain 27B47, Nimbus xcode_27_2 VM)

Compiled with `metal -c -target <triple> -ffast-math` (q13, q14: air64-apple-ios17.0; q15 also
air64-apple-ios18.0, air64-apple-macos15.0 and air64-apple-macos26.0), then `metallib`. The .air
and .metallib outputs live outside the repository (metal-refs/probes4-refs of the Apple Cross
session's notes). Ours compiles all three byte-exact (commit "precise and fast divide, ...").

- q13_divide: `precise::divide` is an `fdiv` without fast-math flags; the function using it gets
  "unsafe-fp-math", "no-infs-fp-math", "no-nans-fp-math" and "no-signed-zeros-fp-math" = "false"
  ("approx-func-fp-math" stays "true"). `fast::divide` is `fdiv reassoc nsz arcp contract afn`, and
  turns no-infs and no-nans off. A plain `/` is `fdiv fast`. `precise::divide(x, y) + fast::divide(x, y)`
  ends as `fmul fast 2.0; fdiv fast` with the precise attributes. `precise::sqrt` is `air.sqrt.f32`,
  `precise::rsqrt` `air.rsqrt.f32` (readnone, like the fast ones), with the fast attributes kept.
- q14_declorder: for `rw.write(rw.read(g) + 1, g)` the module declares `air.read_texture_2d` before
  `air.write_texture_2d`; `air.fast_fmax`/`fmin` (free-function wrappers) are declared before the texture
  intrinsics, `air.sample_texture_2d` last though used in an earlier kernel; a builtin called directly
  (`__metal_cos(x, __METAL_MAYBE_FAST_MATH__)`) has its intrinsic declared right after the first entry
  point calling it so, not with the others at the end.
- q15_texread: texture reads at AIR 2.6 and 2.7 (iOS 17, iOS 18, macOS 15) take no sampler and no
  second coordinate: `air.read_texture_2d.v4f32(tex, <2 x i32>, i32 lod, i32 acc)`, 1d `(tex, i32, i32, i32)`,
  3d `(tex, <3 x i32>, i32, i32)`, 2d_array `(tex, <2 x i32>, i32 slice, i32, i32)`, 1d_array
  `(tex, i32, i32, i32, i32)`, cube `(tex, <2 x i32>, i32 face, i32, i32)`, cube_array `(tex, <2 x i32>,
  i32 face, i32 slice, i32, i32)`, 2d_ms `(tex, <2 x i32>, i32 sample, i32)`, buffer `(tex, i32, i32)`,
  depth_2d `(tex, i32, <2 x i32>, i32, i32)`, depth_2d_ms `(tex, i32, <2 x i32>, i32, i32)`,
  depth_2d_array `(tex, i32, <2 x i32>, i32, i32, i32)`, depth_cube `(tex, i32, <2 x i32>, i32, i32, i32)`,
  uint/int textures `.u.v4i32`/`.s.v4i32`. At AIR 2.8 (macOS 26) every read takes
  `air.get_read_sampler()` after the texture and the non-array, non-cube kinds a second coordinate
  (`<2 x i32>` zero) after the first.
