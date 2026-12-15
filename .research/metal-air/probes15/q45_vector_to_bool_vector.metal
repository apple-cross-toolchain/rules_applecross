#include <metal_stdlib>
using namespace metal;
// q45: vectors converted to bool vectors
kernel void v_h2(device const half2 *a [[buffer(0)]], device bool2 *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = bool2(a[i]); }
kernel void v_f3(device const float3 *a [[buffer(0)]], device bool3 *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = bool3(a[i]); }
kernel void v_f4(device const float4 *a [[buffer(0)]], device bool4 *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = static_cast<bool4>(a[i]); }
kernel void v_b2(device const bfloat2 *a [[buffer(0)]], device bool2 *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = bool2(a[i]); }
kernel void v_i2(device const int2 *a [[buffer(0)]], device bool2 *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = bool2(a[i]); }
kernel void v_u4(device const uchar4 *a [[buffer(0)]], device bool4 *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = bool4(a[i]); }
kernel void v_hany(device const half4 *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = any(bool4(a[i])); }
