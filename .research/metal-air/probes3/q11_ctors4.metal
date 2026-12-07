#include <metal_stdlib>
using namespace metal;
constant float arr[4] = { 1.0, 2.0, 3.0, 4.0 };
struct S { float a; float2 b; };
constant S s = { 1.0, float2(2.0, 3.0) };
fragment float4 arrays(float4 p [[position]], uint i [[primitive_id]]) { return float4(arr[i & 3] + s.a, s.b, 1); }
