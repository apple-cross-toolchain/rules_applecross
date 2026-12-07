#include <metal_stdlib>
using namespace metal;
constant float3x3 m33 = float3x3(float3(0.299, 0.587, 0.114), float3(0.596, -0.274, -0.322), float3(0.212, -0.523, 0.311));
fragment float4 only_float_matrix(float4 p [[position]]) { return float4(m33 * p.xyz, 1); }
