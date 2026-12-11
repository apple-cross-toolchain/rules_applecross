; llvm-no-pow2-recurrence.patch: %k is 2, 4, 8, ...; with -value-tracking-no-pow2-recurrence InstCombine keeps
; x % k a urem, without it LLVM 15 proves %k a power of two and makes it x & (k - 1).
target triple = "spir64"

define i32 @rec(i32 %x, i32 %n) {
entry:
  br label %loop

loop:
  %k = phi i32 [ 2, %entry ], [ %k2, %loop ]
  %s = phi i32 [ 0, %entry ], [ %s2, %loop ]
  %m = urem i32 %x, %k
  %s2 = add i32 %s, %m
  %k2 = shl nuw i32 %k, 1
  %c = icmp ule i32 %k2, %n
  br i1 %c, label %loop, label %exit

exit:
  ret i32 %s2
}
