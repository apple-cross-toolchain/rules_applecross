#include <metal_stdlib>
using namespace metal;
// float4 from one float (splat or first element?)
float f(float4 v) { return v.x + v.y + v.z + v.w; }
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { float a = o[i]; o[i] = f({a}); }
