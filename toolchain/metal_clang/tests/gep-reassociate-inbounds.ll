; gep-reassociate-inbounds.ll: llvm-gep-reassociate-inbounds.patch. InstCombine reassociates the loop's
; gep(gep(%in, %v), %a) to put the invariant %a first; check.sh wants the new GEPs inbounds with
; -instcombine-reassociated-gep-inbounds and not without it (%a's sign is unknown).
target triple = "spir64"

define void @f(float addrspace(1)* %in, float addrspace(1)* %out, i64 %a, i64 %n) {
entry:
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %i1, %loop ]
  %v = mul nsw i64 %i, %n
  %p = getelementptr inbounds float, float addrspace(1)* %in, i64 %v
  %q = getelementptr inbounds float, float addrspace(1)* %p, i64 %a
  %x = load float, float addrspace(1)* %q, align 4
  store float %x, float addrspace(1)* %out, align 4
  %i1 = add nuw nsw i64 %i, 1
  %c = icmp slt i64 %i1, %n
  br i1 %c, label %loop, label %exit

exit:
  ret void
}
