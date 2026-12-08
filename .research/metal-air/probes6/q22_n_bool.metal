#include <metal_stdlib>
using namespace metal;
// bool2 from bools
int f(bool2 v) { return v.x ? 1 : (v.y ? 2 : 3); }
kernel void k(device int *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = f({o[i] > 0, true}); }
