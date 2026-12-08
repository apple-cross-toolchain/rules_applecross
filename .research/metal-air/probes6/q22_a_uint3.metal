#include <metal_stdlib>
using namespace metal;
// uint3 from three uints (MLX's shape)
uint f(uint3 e) { return e.x + e.y * 2 + e.z * 3; }
kernel void k(device uint *o [[buffer(0)]], uint3 g [[thread_position_in_grid]]) { o[g.x] = f({2 * g.x, g.y, g.z}); }
