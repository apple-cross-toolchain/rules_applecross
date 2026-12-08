#include <metal_stdlib>
using namespace metal;
// a template deducing T from vec<T, 2> with a braced list
template <typename T> T f(vec<T, 2> v) { return v.x + v.y; }
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { float a = o[i]; o[i] = f({a, 2.0f}); }
