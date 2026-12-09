// a system-scope fence as MLX's fence.metal spells it: thread_scope from the internal macro's value
#pragma METAL internals : enable
#include <metal_stdlib>
using namespace metal;
#ifndef __METAL_MEMORY_SCOPE_SYSTEM__
#define __METAL_MEMORY_SCOPE_SYSTEM__ 3
#endif
kernel void k(device uint *o [[buffer(0)]], uint i [[thread_position_in_grid]]) {
  o[i] = 1u;
  atomic_thread_fence(mem_flags::mem_device, memory_order_seq_cst, static_cast<thread_scope>(__METAL_MEMORY_SCOPE_SYSTEM__));
  o[i + 1] = 2u;
}
