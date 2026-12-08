#include <metal_stdlib>
using namespace metal;
// half4 from float values
half f(half4 v) { return v.x + v.w; }
kernel void k(device half *o [[buffer(0)]], device float *x [[buffer(1)]], uint i [[thread_position_in_grid]]) { float a = x[i]; o[i] = f({a, 1.0f, a, 2.0f}); }
