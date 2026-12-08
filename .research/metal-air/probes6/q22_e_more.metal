#include <metal_stdlib>
using namespace metal;
// float2 from three floats (more elements)
float f(float2 v) { return v.x + v.y; }
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { float a = o[i]; o[i] = f({a, 2.0f, 3.0f}); }
