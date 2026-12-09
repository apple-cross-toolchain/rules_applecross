# Probes of 2026-12-09, batch 7: Metal 3.2's scopes, fences, coherent buffers and os_log (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target <triple> -ffast-math` for air64-apple-macos26.0, ios26.0 and ios17.0 (q26 also
macos14.0, with and without `-fmetal-enable-logging`), and a subset for macos15.0 and ios18.0. Black-box
provenance: what Xcode emits, or which diagnostics it gives, for these inputs. The outputs live outside the
repository (metal-refs/probes7-refs). No disassembly of Apple's compiler.

`__METAL_VERSION__` (q26c): 310 for ios17 and macos14, 320 for ios18 and macos15, 400 for ios26 and macos26.
Everything below compiles from 320 on and is unknown at 310 ("unknown type name 'thread_scope'", "'coherent'",
"'os_log'").

## q24: thread_scope, mem_flags, atomic_thread_fence
- thread_scope_thread 0, thread_scope_threadgroup 1, thread_scope_device 2, thread_scope_simdgroup 4 (q24a); the
  macros `__METAL_MEMORY_SCOPE_{THREAD,THREADGROUP,DEVICE,SYSTEM,SIMDGROUP}__` are 0, 1, 2, 3, 4 in every
  version, ios17's included (q24c).
- mem_flags: none 0, device 1, threadgroup 2, texture 4, device | threadgroup 3 (q24b).
- `atomic_thread_fence(flags, order, scope)` is `air.atomic.fence(i32 flags, i32 order, i32 scope)`, declared
  `mustprogress nounwind willreturn`; memory_order_seq_cst is 5 and relaxed 0; with no scope, the device's (2);
  `static_cast<thread_scope>(__METAL_MEMORY_SCOPE_SYSTEM__)` gives 3 (q24d-f). memory_order_acquire, release and
  acq_rel aren't declared, even at 400; at 310 neither is seq_cst.

## q25: coherent buffers
`volatile coherent(system) device uint *p`: each load and store through it is `air.load.system_coherent.volatile.i32.p1i32`
/ `air.store.system_coherent.volatile.i32.p1i32` (pointer `noundef nonnull align 4` at the call, `nofree nounwind
willreturn` there, `mustprogress nofree nounwind willreturn` declared); `coherent(device)` names `device_coherent`;
without `volatile` the names lose `.volatile` and the pointer is `nocapture readonly` / `writeonly`. The argument's
metadata is a buffer's as without `coherent`.

## q26: os_log
`constant os_log logger("mlx", "probe")` and its `log_debug`, `os_log_default`'s `log`, `log_info`, `log_error`:
without `-fmetal-enable-logging` (rules_apple's invocation) nothing of them is emitted, but an object of the user's
leaves `@llvm.global_ctors = appending global [0 x ...] zeroinitializer`; with the flag, `air.os_log` calls.
