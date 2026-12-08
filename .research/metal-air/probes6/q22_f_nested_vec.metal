#include <metal_stdlib>
using namespace metal;
// float4 from a float2 and two floats
float f(float4 v) { return v.x + v.w; }
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { float a = o[i]; o[i] = f({float2(a, 1.0f), a, 2.0f}); }
