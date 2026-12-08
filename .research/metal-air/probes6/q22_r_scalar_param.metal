#include <metal_stdlib>
using namespace metal;
// a scalar parameter from a one-element list
float f(float x) { return x * 2.0f; }
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = f({o[i]}); }
