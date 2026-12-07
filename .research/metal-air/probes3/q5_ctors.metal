#include <metal_stdlib>
using namespace metal;
constant float3 luminanceWeighting = float3(0.2125, 0.7154, 0.0721);
constant float3x3 RGBtoYIQ = float3x3(float3(0.299, 0.587, 0.114), float3(0.596, -0.274, -0.322), float3(0.212, -0.523, 0.311));
constant float3x3 YIQtoRGB = float3x3(float3(1.0, 0.956, 0.621), float3(1.0, -0.272, -0.647), float3(1.0, -1.105, 1.702));
fragment half4 wb(float4 p [[position]], texture2d<half> t [[texture(0)]], sampler s [[sampler(0)]], constant float &temp [[buffer(1)]]) {
    half4 c = t.sample(s, p.xy); float3 yiq = RGBtoYIQ * float3(c.rgb); yiq.b = clamp(yiq.b + temp * 0.5226 * 0.1, -0.5226, 0.5226);
    float3 rgb = YIQtoRGB * yiq; return half4(half3(rgb) * half(dot(float3(c.rgb), luminanceWeighting)), c.a);
}
constant half3 warmFilter = half3(0.93, 0.54, 0.0);
constant half3x3 hRGBtoYIQ = half3x3(half3(0.299, 0.587, 0.114), half3(0.596, -0.274, -0.322), half3(0.212, -0.523, 0.311));
fragment half4 wbh(float4 p [[position]], texture2d<half> t [[texture(0)]], sampler s [[sampler(0)]]) { half4 c = t.sample(s, p.xy); return half4(hRGBtoYIQ * c.rgb + warmFilter, c.a); }
