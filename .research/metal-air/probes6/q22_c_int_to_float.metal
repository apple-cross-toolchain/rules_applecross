#include <metal_stdlib>
using namespace metal;
// float4 from int constants and an int variable
float f(float4 v) { return v.x + v.w; }
kernel void k(device float *o [[buffer(0)]], device int *n [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = f({1, 2, n[i], 4}); }
