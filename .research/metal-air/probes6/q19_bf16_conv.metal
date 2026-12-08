#include <metal_stdlib>
using namespace metal;
// bfloat classification and conversions with half (which forms MSL takes, and what Xcode emits)
kernel void k_isnan(device const bfloat *a [[buffer(0)]], device int *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = isnan(a[i]) ? 1 : 0; }
kernel void k_isinf(device const bfloat *a [[buffer(0)]], device int *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = isinf(a[i]) ? 1 : 0; }
kernel void k_isfinite(device const bfloat *a [[buffer(0)]], device int *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = isfinite(a[i]) ? 1 : 0; }
kernel void k_signbit(device const bfloat *a [[buffer(0)]], device int *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = signbit(a[i]) ? 1 : 0; }
kernel void k_static_h2b(device const half *h [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = static_cast<bfloat>(h[i]); }
kernel void k_static_b2h(device const bfloat *b [[buffer(0)]], device half *h [[buffer(1)]], uint i [[thread_position_in_grid]]) { h[i] = static_cast<half>(b[i]); }
kernel void k_cstyle_h2b(device const half *h [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = (bfloat)h[i]; }
kernel void k_vec_h2b(device const half4 *h [[buffer(0)]], device bfloat4 *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = bfloat4(h[i]); }
