#include <metal_stdlib>
using namespace metal;
// float4 from an empty list
float f(float4 v) { return v.x + v.y + v.z + v.w; }
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = f({}); }
