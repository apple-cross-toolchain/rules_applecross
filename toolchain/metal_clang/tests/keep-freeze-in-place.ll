; llvm-instcombine-keep-freeze-in-place.patch: the freezes InstCombine moves, each kept with
; -instcombine-keep-freeze-in-place, as Metal's compiler keeps the freeze on a value a SIMD shuffle moves.
; @push: a frozen fast add. LLVM 15 pushes the freeze onto %x and drops the add's flags (nnan, ninf).
; @phi: a frozen phi with a constant incoming value. LLVM 15 folds the freeze into the phi's other incoming value.
target triple = "spir64"

define float @push(float %x) {
  %a = fadd fast float %x, 1.000000e+00
  %f = freeze float %a
  ret float %f
}

define float @phi(i1 %c, float %x) {
entry:
  br i1 %c, label %then, label %join

then:
  br label %join

join:
  %p = phi float [ 0.000000e+00, %entry ], [ %x, %then ]
  %f = freeze float %p
  ret float %f
}
