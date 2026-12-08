#include <metal_stdlib>
using namespace metal;
// simd votes and fill-shuffles, float atomics (what Xcode emits for which inputs)
kernel void k_any(device int *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = simd_any(o[i] > 3) ? 1 : 0; }
kernel void k_all(device int *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = simd_all(o[i] > 3) ? 1 : 0; }
kernel void k_fill_down(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = simd_shuffle_and_fill_down(o[i], 1.0f, ushort(2)); }
kernel void k_fill_up(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = simd_shuffle_and_fill_up(o[i], 0.0f, ushort(1)); }
kernel void k_fill_down_mod(device half *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = simd_shuffle_and_fill_down(o[i], half(1), ushort(2), ushort(8)); }
kernel void k_excl_prod(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = simd_prefix_exclusive_product(o[i]); }
kernel void k_lane(device ushort *o [[buffer(0)]], uint i [[thread_position_in_grid]], ushort l [[thread_index_in_simdgroup]], ushort w [[threads_per_simdgroup]]) { o[i] = l + w; }
kernel void k_fload(device atomic_float *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = atomic_load_explicit(&a[i], memory_order_relaxed); }
kernel void k_fstore(device atomic_float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { atomic_store_explicit(&a[i], 2.0f, memory_order_relaxed); }
kernel void k_fxchg(device atomic_float *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = atomic_exchange_explicit(&a[i], 3.0f, memory_order_relaxed); }
kernel void k_fcas(device atomic_float *a [[buffer(0)]], device int *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { float e = 1.0f; o[i] = atomic_compare_exchange_weak_explicit(&a[i], &e, 4.0f, memory_order_relaxed, memory_order_relaxed) ? 1 : 0; }
kernel void k_fadd(device atomic_float *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = atomic_fetch_add_explicit(&a[i], 1.0f, memory_order_relaxed); }
