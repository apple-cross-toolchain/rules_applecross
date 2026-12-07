#include <metal_stdlib>
using namespace metal;
struct VOut { float4 pos [[position]]; float2 tc [[user(texturecoord)]]; float2 tc2 [[user(texturecoord2)]]; float3 n; half4 c [[user(colour)]]; };
vertex VOut v(uint vid [[vertex_id]], const device packed_float3 *p [[buffer(0)]]) { VOut o; o.pos = float4(float3(p[vid]), 1); o.tc = o.pos.xy; o.tc2 = o.pos.zw; o.n = float3(p[vid]); o.c = half4(1); return o; }
struct FIn { float2 tc [[user(texturecoord)]]; float2 tc2 [[user(texturecoord2)]]; float3 n; half4 c [[user(colour)]]; };
fragment half4 f(FIn in [[stage_in]], texture2d<half> t [[texture(0)]], sampler s [[sampler(0)]]) { return t.sample(s, in.tc) + t.sample(s, in.tc2) * in.c + half4(half3(in.n), 1); }
struct FIn2 { float2 tc [[user(texturecoord)]] [[center_no_perspective]]; float4 flat_c [[user(fc)]] [[flat]]; };
fragment float4 f2(FIn2 in [[stage_in]]) { return float4(in.tc, 0, 1) + in.flat_c; }
