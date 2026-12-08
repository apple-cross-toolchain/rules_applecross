#include <metal_stdlib>
using namespace metal;
// overloads by width: f(float2) and f(float3)
float f(float2 v) { return v.x; }
float f(float3 v) { return v.z; }
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { float a = o[i]; o[i] = f({a, 2.0f}) + f({a, 2.0f, 3.0f}); }
