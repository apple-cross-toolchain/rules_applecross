; llvm-icmp-invert-one-use.patch: %safe (sge, non-canonical) decides two branches. With
; -instcombine-icmp-invert-one-use InstCombine keeps it sge; without it LLVM 15 inverts it to slt and swaps both
; branches. %once has one use and is inverted either way.
target triple = "spir64"

declare void @f(i32)

define void @two(i32 %a, i32 %b) {
entry:
  %safe = icmp sge i32 %a, %b
  br i1 %safe, label %x, label %y

x:
  call void @f(i32 1)
  br label %m

y:
  call void @f(i32 2)
  br label %m

m:
  br i1 %safe, label %z, label %w

z:
  call void @f(i32 3)
  ret void

w:
  call void @f(i32 4)
  ret void
}

define void @one(i32 %a, i32 %b) {
entry:
  %once = icmp sle i32 %a, %b
  br i1 %once, label %x, label %y

x:
  call void @f(i32 1)
  ret void

y:
  call void @f(i32 2)
  ret void
}
