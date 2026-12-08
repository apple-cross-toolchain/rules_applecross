#include <metal_stdlib>
using namespace metal;
// isnan of a bool (MLX arg_reduce ArgMin<bool>)
kernel void k(device const bool *a [[buffer(0)]], device int *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = isnan(a[i]) ? 1 : 0; }
