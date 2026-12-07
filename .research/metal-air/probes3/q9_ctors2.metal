#include <metal_stdlib>
using namespace metal;
constant float3 lw = float3(0.2125, 0.7154, 0.0721);
fragment float4 only_vector(float4 p [[position]]) { return float4(dot(p.xyz, lw)); }
