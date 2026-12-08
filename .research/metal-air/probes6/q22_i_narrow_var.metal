#include <metal_stdlib>
using namespace metal;
// uint2 from int variables (narrowing at run time)
uint f(uint2 v) { return v.x + v.y; }
kernel void k(device uint *o [[buffer(0)]], device int *n [[buffer(1)]], uint i [[thread_position_in_grid]]) { int a = n[i]; o[i] = f({a, a + 1}); }
