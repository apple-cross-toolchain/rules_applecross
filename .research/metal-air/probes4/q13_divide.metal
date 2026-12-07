#include <metal_stdlib>
using namespace metal;
kernel void k_pdiv(device float *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = precise::divide(a[i], b[i]); }
kernel void k_fdiv(device float *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = fast::divide(a[i], b[i]); }
kernel void k_plain(device float *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = a[i] / b[i]; }
kernel void k_pdiv2(device float2 *a [[buffer(0)]], device float2 *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = precise::divide(a[i], b[i]); }
kernel void k_pdiv_h(device half *a [[buffer(0)]], device half *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = precise::divide(a[i], b[i]); }
kernel void k_mix_pf(device float *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = precise::divide(a[i], b[i]) + fast::divide(a[i], b[i]); }
kernel void k_mix_fp(device float *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = fast::divide(a[i], b[i]) + precise::divide(a[i], b[i]); }
kernel void k_pdiv_sin(device float *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = sin(precise::divide(a[i], b[i])) * 3.0f; }
kernel void k_pdiv_const(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = precise::divide(a[i], 3.0f); }
kernel void k_psqrt(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = precise::sqrt(a[i]) + a[i] * 2.0f; }
kernel void k_prsqrt(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = precise::rsqrt(a[i]); }
