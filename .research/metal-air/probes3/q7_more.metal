#include <metal_stdlib>
using namespace metal;
kernel void k_frexp_v2(device float2 *a [[buffer(0)]], device int2 *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { int2 x; a[i] = frexp(a[i], x); e[i] = x; }
kernel void k_frexp_v3(device float3 *a [[buffer(0)]], device int3 *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { int3 x; a[i] = frexp(a[i], x); e[i] = x; }
kernel void k_frexp_h4(device half4 *a [[buffer(0)]], device int4 *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { int4 x; a[i] = frexp(a[i], x); e[i] = x; }
kernel void k_ldexp_h(device half *a [[buffer(0)]], device int *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = ldexp(a[i], e[i]); }
kernel void k_ldexp_v4(device float4 *a [[buffer(0)]], device int4 *e [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = ldexp(a[i], e[i]); }
kernel void k_nextafter(device float *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = nextafter(a[i], b[i]); }
kernel void k_nextafter_h(device half *a [[buffer(0)]], device half *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = nextafter(a[i], b[i]); }
kernel void k_divide(device float *a [[buffer(0)]], device float *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { a[i] = precise::divide(a[i], b[i]) + fast::divide(a[i], b[i]); }
kernel void k_modf(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { float ip; a[i] = modf(a[i], ip) + ip; }
kernel void k_sincos(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { float c; a[i] = sincos(a[i], c) + c; }
