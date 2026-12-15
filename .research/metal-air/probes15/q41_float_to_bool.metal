#include <metal_stdlib>
using namespace metal;
// q41: floating -> bool conversions, and bool arithmetic results
kernel void c_hb(device const half *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = static_cast<bool>(a[i]); }
kernel void c_fb(device const float *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = static_cast<bool>(a[i]); }
kernel void c_hbi(device const half *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { bool b = a[i]; o[i] = b; }
kernel void c_hif(device const half *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = a[i] ? 1.0f : 2.0f; }
kernel void c_hand(device const half *a [[buffer(0)]], device const half *b [[buffer(1)]], device bool *o [[buffer(2)]], uint i [[thread_position_in_grid]]) { o[i] = a[i] && b[i]; }
kernel void c_hnot(device const half *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = !a[i]; }
kernel void c_h2b(device const half2 *a [[buffer(0)]], device bool2 *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = bool2(a[i]); }
kernel void c_bf(device const bfloat *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = static_cast<bool>(a[i]); }
template <typename T> bool tb(T x) { return static_cast<bool>(x); }
kernel void c_htmpl(device const half *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = tb(a[i]); }
kernel void c_bpow(device const bool *a [[buffer(0)]], device const bool *b [[buffer(1)]], device bool *o [[buffer(2)]], uint i [[thread_position_in_grid]]) { o[i] = metal::pow(float(a[i]), float(b[i])); }
