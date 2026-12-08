#include <metal_stdlib>
using namespace metal;
// a braced list as a vector argument (MLX's elem_to_loc_2_nd({N * index.x, index.y, index.z}, ...))
template <typename T> T loc(uint3 e, int n) { return T(e.x * n + e.y + e.z); }
kernel void k_braced(device int *o [[buffer(0)]], uint3 g [[thread_position_in_grid]]) { o[g.x] = loc<int>({2 * g.x, g.y, g.z}, 3); }
