; llvm-air-address-space-aa.patch: with -air-address-space-aa, a store into another AIR address space
; doesn't make GVN load the same float again (one load: the cases marked "1"); where a space isn't certain
; it does, as without the option (two loads: "2"). check.sh counts each function's loads, both ways.
target datalayout = "e-p:64:64:64-i1:8:8-i8:8:8-i16:16:16-i32:32:32-i64:64:64-f32:32:32-f64:64:64-v16:16:16-v24:32:32-v32:32:32-v48:64:64-v64:64:64-v96:128:128-v128:128:128-v192:256:256-v256:256:256-v512:512:512-v1024:1024:1024-n8:16:32"
target triple = "spir64"

; 1: an alloca (thread)
define float @dev_alloca(float addrspace(1)* %x) {
  %t = alloca float
  %a = load float, float addrspace(1)* %x
  store float 1.0, float* %t
  %b = load float, float addrspace(1)* %x
  %r = fadd float %a, %b
  ret float %r
}

; 1: an explicit thread parameter
define float @dev_thread(float addrspace(1)* %x, float* "air-thread" %t) {
  %a = load float, float addrspace(1)* %x
  store float 1.0, float* %t
  %b = load float, float addrspace(1)* %x
  %r = fadd float %a, %b
  ret float %r
}

; 1: threadgroup
define float @dev_tg(float addrspace(1)* %x, float addrspace(3)* %t) {
  %a = load float, float addrspace(1)* %x
  store float 1.0, float addrspace(3)* %t
  %b = load float, float addrspace(1)* %x
  %r = fadd float %a, %b
  ret float %r
}

; 1: constant against device
define float @const_dev(float addrspace(2)* %c, float addrspace(1)* %t) {
  %a = load float, float addrspace(2)* %c
  store float 1.0, float addrspace(1)* %t
  %b = load float, float addrspace(2)* %c
  %r = fadd float %a, %b
  ret float %r
}

; 1: a device pointer through a flat one, against a thread parameter
define float @flat_dev_thread(float addrspace(1)* %x, float* "air-thread" %t) {
  %f = addrspacecast float addrspace(1)* %x to float*
  %p = getelementptr inbounds float, float* %f, i64 2
  %a = load float, float* %p
  store float 1.0, float* %t
  %b = load float, float* %p
  %r = fadd float %a, %b
  ret float %r
}

; 2: device against device
define float @dev_dev(float addrspace(1)* %x, float addrspace(1)* %t) {
  %a = load float, float addrspace(1)* %x
  store float 1.0, float addrspace(1)* %t
  %b = load float, float addrspace(1)* %x
  %r = fadd float %a, %b
  ret float %r
}

; 2: a flat parameter not marked thread (its space wasn't inferred: it may be device memory)
define float @dev_flat(float addrspace(1)* %x, float* %t) {
  %a = load float, float addrspace(1)* %x
  store float 1.0, float* %t
  %b = load float, float addrspace(1)* %x
  %r = fadd float %a, %b
  ret float %r
}

; 2: generic (8)
define float @dev_generic(float addrspace(1)* %x, float addrspace(8)* %t) {
  %a = load float, float addrspace(1)* %x
  store float 1.0, float addrspace(8)* %t
  %b = load float, float addrspace(1)* %x
  %r = fadd float %a, %b
  ret float %r
}

; 2: a thread parameter against a flat pointer loaded from memory
define float @thread_loaded(float* "air-thread" %t, float** %pp) {
  %p = load float*, float** %pp
  %a = load float, float* %t
  store float 1.0, float* %p
  %b = load float, float* %t
  %r = fadd float %a, %b
  ret float %r
}
