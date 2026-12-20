; llvm-fmul-no-distribute.patch: (x + 0.055) * C and (0.75 - x) * C. With -instcombine-fmul-no-distribute InstCombine
; keeps each as an fadd or fsub then an fmul; without it LLVM 15 distributes the multiply (an fmul then an fadd/fsub).
target triple = "spir64"

define float @add(float %x) {
  %a = fadd fast float %x, 0x3FAC28F5C0000000
  %m = fmul fast float %a, 0x3FEE54EDE0000000
  ret float %m
}

define float @sub(float %x) {
  %s = fsub fast float 7.500000e-01, %x
  %m = fmul fast float %s, 0x3FF5555560000000
  ret float %m
}
