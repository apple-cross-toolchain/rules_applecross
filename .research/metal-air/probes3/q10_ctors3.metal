#include <metal_stdlib>
using namespace metal;
constant half3x3 hm = half3x3(half3(0.299, 0.587, 0.114), half3(0.596, -0.274, -0.322), half3(0.212, -0.523, 0.311));
fragment half4 only_half_matrix(float4 p [[position]]) { return half4(hm * half3(p.xyz), 1); }
