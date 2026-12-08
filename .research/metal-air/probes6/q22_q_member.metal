#include <metal_stdlib>
using namespace metal;
// a member function and a constructor taking a vector
struct S { float4 v; S(float4 x) : v(x) {} float g(float2 w) const { return v.x + w.y; } };
kernel void k(device float *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { float a = o[i]; S s({a, 1.0f, 2.0f, 3.0f}); o[i] = s.g({a, 4.0f}); }
