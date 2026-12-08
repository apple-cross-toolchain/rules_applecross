# Our clang for Metal shaders

`relax_metal` compiles MSL to AIR with LLVM 15's clang (the last LLVM with the typed pointers AIR uses).
MSL's `bfloat` needs a 16-bit bfloat type with arithmetic, conversions and constant folding in its own
format; clang 15 has none on spir64. `bf16-spir.patch` backports it from later open-source clang (the
patch's header names the two llvm-project commits; nothing of Apple's).

- `build.sh OUT_DIR` builds LLVM 15.0.6's clang with the patch and the LLVM tools `metal` and `metallib`
  run, with no backends, and packs them like LLVM's release archives:
  `clang+llvm-15.0.6-bf16-{x86_64-linux-gnu,aarch64-linux-gnu,arm64-apple-darwin}.tar.xz`.
  It is deterministic on Linux: two builds from scratch on one host give the same archive (checked on
  aarch64: 670 s each on 9 cores, 26 MB). On macOS the binaries are, the archive's member order may not be.
- `.github/workflows/metal-clang.yml` runs it on GitHub's free runners when anything here changes,
  publishes `metal-clang-15.0.6-bf16.N`, and opens a pull request moving the pin
  (`toolchain/metal_llvm.bzl`'s release and `toolchain/metal_clang.sha256`). Other pull requests fetch the
  pinned archives; they never build clang.
- Intel Macs: none (upstream published no LLVM 15.0.6 for them either).
