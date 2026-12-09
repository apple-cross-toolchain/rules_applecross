; infer-mem-attrs.ll: llvm-mem-intrinsic-attrs.patch. infer-address-spaces remakes each call below with its
; pointers' address spaces; check.sh wants each still with its attributes, metadata and tail-call kind, but
; no nonnull on an operand now in another address space.
target triple = "spir64"

define void @f(i8 addrspace(1)* %g, i8 addrspace(3)* %l) {
  %gf = addrspacecast i8 addrspace(1)* %g to i8*
  %lf = addrspacecast i8 addrspace(3)* %l to i8*
  tail call void @llvm.memcpy.p0i8.p0i8.i64(i8* noundef nonnull align 4 dereferenceable(16) %lf, i8* noundef nonnull align 4 dereferenceable(16) %gf, i64 16, i1 false) #1, !tbaa.struct !0, !home !2
  call void @llvm.memmove.p0i8.p0i8.i64(i8* align 4 %lf, i8* align 4 %gf, i64 16, i1 false) #1, !home !2
  call void @llvm.memset.p0i8.i64(i8* align 4 %lf, i8 0, i64 16, i1 false) #1, !home !2
  ret void
}

declare void @llvm.memcpy.p0i8.p0i8.i64(i8* noalias nocapture writeonly, i8* noalias nocapture readonly, i64, i1 immarg) #0
declare void @llvm.memmove.p0i8.p0i8.i64(i8* nocapture writeonly, i8* nocapture readonly, i64, i1 immarg) #0
declare void @llvm.memset.p0i8.i64(i8* nocapture writeonly, i8, i64, i1 immarg) #0

attributes #0 = { argmemonly nocallback nofree nounwind willreturn }
attributes #1 = { nounwind }

!0 = !{i64 0, i64 16, !1}
!1 = !{!"omnipotent char"}
!2 = !{!"f"}
