#include <metal_stdlib>
using namespace metal;
// bfloat storage and conversions (what Xcode emits for which inputs)
kernel void k_copy(device const bfloat *a [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = a[i]; }
kernel void k_to_float(device const bfloat *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = float(a[i]); }
kernel void k_from_float(device const float *a [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat(a[i]); }
kernel void k_add(device const bfloat *a [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = a[i] + b[i]; }
kernel void k_mul_f(device const bfloat *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = float(a[i]) * b[i]; }
kernel void k_vec4(device const bfloat4 *a [[buffer(0)]], device float4 *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = float4(a[i]) + b[i]; }
kernel void k_vec4_back(device const float4 *a [[buffer(0)]], device bfloat4 *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat4(a[i]); }
kernel void k_vec2_add(device const bfloat2 *a [[buffer(0)]], device bfloat2 *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = a[i] + b[i]; }
kernel void k_half_mixed(device const bfloat *a [[buffer(0)]], device const half *h [[buffer(1)]], device float *o [[buffer(2)]], uint i [[thread_position_in_grid]]) { o[i] = float(a[i]) + float(h[i]); }
kernel void k_half_to_bf(device const half *h [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat(h[i]); }
kernel void k_bf_to_half(device const bfloat *a [[buffer(0)]], device half *h [[buffer(1)]], uint i [[thread_position_in_grid]]) { h[i] = half(a[i]); }
kernel void k_int(device const int *a [[buffer(0)]], device bfloat *b [[buffer(1)]], device int *c [[buffer(2)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat(a[i]); c[i] = int(b[i]); }
kernel void k_sqrt(device const bfloat *a [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat(sqrt(a[i])); }
kernel void k_fma(device const bfloat *a [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat(fma(a[i], b[i], a[i])); }
kernel void k_cmp(device const bfloat *a [[buffer(0)]], device const bfloat *b [[buffer(1)]], device int *o [[buffer(2)]], uint i [[thread_position_in_grid]]) { o[i] = a[i] < b[i] ? 1 : 0; }
kernel void k_tg(device const bfloat *a [[buffer(0)]], device bfloat *b [[buffer(1)]], threadgroup bfloat *s [[threadgroup(0)]], uint i [[thread_position_in_grid]], uint l [[thread_index_in_threadgroup]]) { s[l] = a[i]; threadgroup_barrier(mem_flags::mem_threadgroup); b[i] = s[(l + 1) % 32]; }
kernel void k_simd(device const bfloat *a [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat(simd_sum(float(a[i]))); }
kernel void k_const(device bfloat *b [[buffer(0)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat(1.5f); }
