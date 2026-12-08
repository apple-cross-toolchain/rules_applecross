#include <metal_stdlib>
using namespace metal;
// overloads by element type: f(float2) and f(int2) with floats
float f(float2 v) { return v.x; }
float f(int2 v) { return float(v.y); }
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { float a = o[i]; o[i] = f({a, 2.0f}); }
