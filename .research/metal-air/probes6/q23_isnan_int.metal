#include <metal_stdlib>
using namespace metal;
// isnan of an int (Xcode: ambiguous, batch 6 first run)
kernel void k(device const int *a [[buffer(0)]], device int *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = isnan(a[i]) ? 1 : 0; }
