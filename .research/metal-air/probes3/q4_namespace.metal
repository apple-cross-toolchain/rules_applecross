#include <metal_stdlib>
using namespace metal;
namespace petal {
constant bool has_alpha [[function_constant(0)]];
constant int mode [[function_constant(1)]];
constant float scale_c = 2.0f;
kernel void scale(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = has_alpha ? a[i] * scale_c : float(mode); }
namespace inner { kernel void twice(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] *= 2; } }
vertex float4 vq(uint vid [[vertex_id]]) { return float4(float(vid), 0, 0, 1); }
fragment half4 fq(float4 p [[position]]) { return half4(half(p.x)); }
}
kernel void outer(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = petal::mode; }
