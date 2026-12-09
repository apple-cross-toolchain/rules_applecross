// a {uint, T} pair (MLX's IndexValPair) copied through threadgroup memory, constant-initialised
#include <metal_stdlib>
using namespace metal;
template <typename T> struct Pair { uint index; T val; };
template <typename T>
void pairs(const device T *x, device uint *y, uint i, uint l, T init) {
  Pair<T> best{0, init};
  if (x[i] < best.val) { best.val = x[i]; best.index = i; }
  threadgroup Pair<T> t[32];
  t[l & 31] = best;
  threadgroup_barrier(mem_flags::mem_threadgroup);
  Pair<T> o = t[(l + 1) & 31];
  y[i] = o.index + uint(o.val);
}
kernel void kb(const device bfloat *x [[buffer(0)]], device uint *y [[buffer(1)]], uint i [[thread_position_in_grid]], uint l [[thread_position_in_threadgroup]]) { pairs<bfloat>(x, y, i, l, bfloat(INFINITY)); }
kernel void kc(const device char *x [[buffer(0)]], device uint *y [[buffer(1)]], uint i [[thread_position_in_grid]], uint l [[thread_position_in_threadgroup]]) { pairs<char>(x, y, i, l, 127); }
kernel void kf(const device float *x [[buffer(0)]], device uint *y [[buffer(1)]], uint i [[thread_position_in_grid]], uint l [[thread_position_in_threadgroup]]) { pairs<float>(x, y, i, l, INFINITY); }
