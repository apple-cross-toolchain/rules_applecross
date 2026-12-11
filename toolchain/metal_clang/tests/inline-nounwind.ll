; llvm-inline-nounwind-every-call.patch: @m's umin, inlined into @k through a nounwind call site, is marked
; nounwind with -inline-nounwind-every-call, and not without it (LLVM 15's rule: the intrinsic is nounwind already).
target triple = "spir64"

define internal i8 @m(i8 %a, i8 %b) #0 {
  %r = call i8 @llvm.umin.i8(i8 %a, i8 %b)
  ret i8 %r
}

define i8 @k(i8 %a, i8 %b) #0 {
  %r = call i8 @m(i8 %a, i8 %b)
  ret i8 %r
}

declare i8 @llvm.umin.i8(i8, i8)

attributes #0 = { nounwind }
