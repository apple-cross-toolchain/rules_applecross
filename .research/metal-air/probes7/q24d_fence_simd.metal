// atomic_thread_fence(mem_flags::mem_device, memory_order_seq_cst, thread_scope_simdgroup) between two stores
#include <metal_stdlib>
using namespace metal;
kernel void k(device uint *o [[buffer(0)]], uint i [[thread_position_in_grid]]) {
  o[i] = 1u;
  atomic_thread_fence(mem_flags::mem_device, memory_order_seq_cst, thread_scope_simdgroup);
  o[i + 1] = 2u;
}
