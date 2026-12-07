#include <metal_stdlib>
using namespace metal;
kernel void k_frexp_f(device float *a [[buffer(0)]], device int *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { int x; a[i] = frexp(a[i], x); e[i] = x; }
kernel void k_frexp_h(device half *a [[buffer(0)]], device int *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { int x; a[i] = frexp(a[i], x); e[i] = x; }
kernel void k_frexp_v(device float4 *a [[buffer(0)]], device int4 *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { int4 x; a[i] = frexp(a[i], x); e[i] = x; }
kernel void k_frexp_tg(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { threadgroup int x; a[i] = frexp(a[i], x) * 2.0f + float(x); }
kernel void k_ldexp(device float *a [[buffer(0)]], device int *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = ldexp(a[i], e[i]); }
