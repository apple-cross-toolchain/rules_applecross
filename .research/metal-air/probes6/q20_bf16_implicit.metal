#include <metal_stdlib>
using namespace metal;
// an implicit half -> bfloat conversion (an error or a conversion in Xcode?)
kernel void k_implicit(device const half *h [[buffer(0)]], device bfloat *b [[buffer(1)]], uint i [[thread_position_in_grid]]) { b[i] = h[i]; }
