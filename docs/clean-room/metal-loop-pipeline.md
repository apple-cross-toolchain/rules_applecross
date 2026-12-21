# Metal: matching Xcode's loop pipeline (LoopRotate + LICM), design

2026-12-20. Status: agreed; investigation (steps 1–3) under way. One finding fixed (thread-memory `this`, below).

## Why

After bf16.10 (main 27b6770), the largest remaining differences from Xcode 27.2's `metal` output are in how loops
are shaped and where code lands around them. None has a single-rule fix; each was parked for that reason
([metal-parked.md](metal-parked.md)):

| Class | Functions (3 targets) | What differs |
|---|---|---|
| Loop shape (`air.is_uniform` first) | 1,404 (MLX) | rotated loop's guard and preheader |
| Phi order | 1,320 (MLX 1,296, llama.cpp 24) | order of `.lcssa`/`.ph` phis LICM leaves in split exits |
| GEP placement | 885 (MLX) | address computations hoisted vs sunk around loops |
| Freeze in loops | MLX reductions, scans | LoopRotate clones a freeze out of single-block loops |
| First differing line is a `phi` | 1,965 (MLX, overlaps the above) | |

Together they cover most of MLX's ~9,900 differing functions, but they overlap and are stacked with other
differences, so the reachable gain is unknown until measured. Upper bound worth the effort only if a few
behaviours explain most of it.

## Scope

In: LoopRotate (header duplication, guard/preheader shape, what gets cloned), LICM (hoist/sink choices,
exit-block splitting and the order of the phis it creates), LCSSA/LoopSimplify where they feed those.
Out: anything that changes results (all candidate changes reorder or place code, they don't reassociate); the
llama.cpp stack (C); unrolling and vectorization (not yet checked; the census in step 2 will say if they matter).

## Method (black-box, as before)

1. **Probe suite (q60s):** our own MSL kernels, each isolating one loop shape: for-loops with and without an
   early exit, single-block loops with a freeze (SIMD shuffle reduce), loops with invariant address math,
   loops whose exit uses several loop values (the phi-order case), nested loops. Compile with Xcode 27.2
   (macOS 14, iOS 17) in a Juicebox container (the reference harness, consumer only), and with ours. Each probe
   names the one decision it tests.
2. **Census over the corpus**, like the compare and fmul censuses: count each loop-shape decision in Xcode's
   output vs ours (guard form, header-clone size, which instructions sit in preheader vs exit, phi order
   relative to creation order), to turn each decision into a measurable rule.
3. **Candidate behaviours from open-source LLVM:** Apple's Metal LLVM is newer than 15. For each decision that
   differs, check whether a later upstream LLVM (16 to 19) behaves like Xcode, by reading upstream's
   LoopRotate/LICM changes and running upstream `opt` on our frontend IR (LLVM 16 still reads typed pointers).
   A match points at a specific upstream change we can port behind a hidden option; no match means a rule we
   infer from the census alone.
4. **One hidden `opt` option per behaviour** (the usual pattern: default off, passed only by our driver, a
   check.sh test both ways), each measured alone on the whole corpus before it is proposed.

## Provenance

- The probes are our own kernels only, written for this; nothing of Apple's goes into them.
- Only their output is recorded: Xcode's compiled `.air`/metallib for each probe, compared with ours. No
  intermediate state, logs or internals of Apple's tools are captured.
- Xcode's outputs are references only (pass/fail and censuses), never transcribed into our code. Upstream LLVM
  is read as open source. No Apple code, binaries' contents or disassembly. Juicebox stays a consumer-only harness.

## Gating

- Per behaviour: whole-corpus gate (three targets), no decreases, the private-cast check clean, its probe
  matching Xcode. Each still needs ~200 functions to ship (these are byte-only, not correctness changes).
- Behaviours that only pay off together are measured together and shipped as one toolchain release.
- Time-box: two days for steps 1–3 (probes, census, upstream comparison), then a go/no-go with numbers before
  any patch. If the census shows no behaviour worth ~200 alone or in a small group, stop and park the family.

## Findings so far

- **Unrotated gemv loops (parked):** our `uniform<T>` operators branch in the loop header; a branch-free form
  rotates all 784 but changes 0 functions, other differences being stacked behind it (see metal-parked.md).
- **`this` is thread memory (fixed, 2026-12-20):** about 628 MLX reduce functions per target differed only in
  the out-of-line helper `LoopedElemToLoc<N,…>::next`: Xcode's LICM keeps its `index` and `offset` in registers
  across the loop (stored once at the exit, the loop rotated); ours stored them every iteration. Not a pass-order
  difference: our flat `this` may alias the constant `shape`/`strides` it reads, so LICM can't promote. Marking
  `this` as thread memory for our AIR alias analysis gave Xcode's helper exactly. Since our codegen keeps one
  flat definition for a method's `thread` and `device` twins, the mark is proven from the calls: a parameter is
  marked only when every call in the module passes thread memory (an alloca, through GEPs and bitcasts, or a
  parameter so proven). Gate: MLX +2,826, llama.cpp +6, no decreases. Probe p56 (our own kernels, Xcode's
  output only) tests it: its out-of-line walker kernels match only with the mark.

## Risks

- Pass interplay: changing rotation shifts everything LICM and later InstCombine see, so gains and losses may
  both be large; the gate catches it, but attribution gets harder.
- Some decisions may depend on Apple's cost model (header size thresholds) that a census can only approximate.
- Porting a later upstream change onto LLVM 15 may pull in dependencies; prefer small, self-contained rules.
