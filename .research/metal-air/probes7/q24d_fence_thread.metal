// atomic_thread_fence(mem_flags::mem_device, memory_order_relaxed, thread_scope_thread) between two stores
#include <metal_stdlib>
using namespace metal;
kernel void k(device uint *o [[buffer(0)]], uint i [[thread_position_in_grid]]) {
  o[i] = 1u;
  atomic_thread_fence(mem_flags::mem_device, memory_order_relaxed, thread_scope_thread);
  o[i + 1] = 2u;
}
