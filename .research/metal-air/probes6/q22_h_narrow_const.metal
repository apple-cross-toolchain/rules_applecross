#include <metal_stdlib>
using namespace metal;
// int2 from float constants (narrowing constants)
int f(int2 v) { return v.x + v.y; }
kernel void k(device int *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = f({1.5f, 2.0f}); }
