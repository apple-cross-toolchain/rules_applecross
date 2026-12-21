; llvm-keep-inf-compare.patch: y == inf and y != -inf, with y = x * 2 and x + 1 under fast math. With
; -instsimplify-keep-inf-compare both compares stay; without it LLVM 15 folds them, the operand's flags
; saying that it's never infinite. (A compare that can't be true for any value, `ogt inf`, still folds.)
target triple = "spir64"

define i1 @eq(float %x) {
  %y = fmul fast float %x, 2.000000e+00
  %c = fcmp fast oeq float %y, 0x7FF0000000000000
  ret i1 %c
}

define i1 @ne(half %x) {
  %y = fadd fast half %x, 0xH3C00
  %c = fcmp fast une half %y, 0xHFC00
  ret i1 %c
}

define i1 @never(float %x) {
  %c = fcmp ogt float %x, 0x7FF0000000000000
  ret i1 %c
}
