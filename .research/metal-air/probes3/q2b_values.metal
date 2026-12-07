#include <metal_stdlib>
using namespace metal;
constant int probe_vals[3] = { (int)(__METAL_MAYBE_FAST_MATH__), (int)(__METAL_FAST_MATH__), (int)(__METAL_PRECISE_MATH__) };
kernel void k_vals(device int *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = probe_vals[i % 3]; }
