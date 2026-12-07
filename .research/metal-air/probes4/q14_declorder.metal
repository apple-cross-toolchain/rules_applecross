#include <metal_stdlib>
using namespace metal;
kernel void k1(texture2d<float, access::read_write> rw [[texture(0)]], uint2 g [[thread_position_in_grid]]) { rw.write(rw.read(g) + 1.0f, g); }
kernel void k2(texture2d<float, access::read_write> rw [[texture(0)]], uint2 g [[thread_position_in_grid]]) { float4 v = rw.read(g); rw.write(v + 1.0f, g); }
kernel void k3(texture2d<float, access::write> w [[texture(0)]], texture2d<float, access::read> r [[texture(1)]], uint2 g [[thread_position_in_grid]]) { w.write(float4(1.0f), g); w.write(r.read(g), g + 1); }
kernel void k4(texture2d<float> t [[texture(0)]], sampler s [[sampler(0)]], device float4 *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = t.sample(s, float2(0.5f)) + fmax(o[i], 1.0f); }
kernel void k5(texture2d<float> t [[texture(0)]], sampler s [[sampler(0)]], device float4 *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = fmin(o[i], 1.0f) + t.sample(s, float2(0.5f)); }
kernel void k6(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = __metal_cos(a[i], __METAL_MAYBE_FAST_MATH__) + cos(a[i] * 2.0f); }
kernel void k7(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = tan(a[i]) + __metal_tan(a[i] * 2.0f, __METAL_MAYBE_FAST_MATH__); }
kernel void k8(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = __metal_exp(a[i], __METAL_MAYBE_FAST_MATH__); }
kernel void k9(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = exp(a[i]) + __metal_log(a[i], __METAL_MAYBE_FAST_MATH__); }
