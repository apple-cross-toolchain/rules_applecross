#include <metal_stdlib>
using namespace metal;
// q47: a value a SIMD shuffle moves, in a loop: where the freeze stays, and the adds' flags
struct cplx { float re, im; };
inline cplx shuf(cplx v, ushort d) { return { simd_shuffle_down(v.re, d), simd_shuffle_down(v.im, d) }; }
kernel void r_float(device const float *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) {
  float v = a[i];
  for (ushort d = 16; d > 0; d >>= 1) v += simd_shuffle_down(v, d);
  o[i] = v;
}
kernel void r_cplx(device const cplx *a [[buffer(0)]], device cplx *o [[buffer(1)]], uint i [[thread_position_in_grid]]) {
  cplx v = a[i];
  for (ushort d = 16; d > 0; d >>= 1) { cplx s = shuf(v, d); v.re += s.re; v.im += s.im; }
  o[i] = v;
}
kernel void r_char(device const char *a [[buffer(0)]], device char *o [[buffer(1)]], uint i [[thread_position_in_grid]]) {
  char v = a[i];
  for (ushort d = 16; d > 0; d >>= 1) v = max(v, simd_shuffle_down(v, d));
  o[i] = v;
}
kernel void s_once(device const float *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) {
  float v = a[i] * 2.0f;
  o[i] = v + simd_shuffle_down(v, 1);
}
