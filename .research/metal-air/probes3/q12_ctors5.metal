#include <metal_stdlib>
using namespace metal;
constant float2x2 m22 = float2x2(1.0, 2.0, 3.0, 4.0);
constant float4x4 id4 = float4x4(1.0);
kernel void mats(device float4 *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = id4 * a[i] + float4(m22 * a[i].xy, 0, 0); }
