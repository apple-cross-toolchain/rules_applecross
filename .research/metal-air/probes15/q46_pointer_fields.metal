#include <metal_stdlib>
using namespace metal;
// q46: pointer fields and locals with address spaces, kept in memory
template <typename T>
struct Loader {
  int n;
  threadgroup T* dst;
  const device T* src;
  constant float* scale;
  device T* out;
  __attribute__((noinline)) void load(int k) const { for (int i = 0; i < n; i++) dst[i * k] = src[i] * scale[0]; }
  __attribute__((noinline)) void next() { src += n; dst += 1; }
};
kernel void k_loader(device const float *a [[buffer(0)]], device float *o [[buffer(1)]], constant float *s [[buffer(2)]], uint i [[thread_position_in_grid]], uint l [[thread_index_in_threadgroup]]) {
  threadgroup float tg[64];
  Loader<float> ld{int(i & 7), tg + l, a, s, o};
  ld.load(2);
  ld.next();
  ld.load(3);
  threadgroup_barrier(mem_flags::mem_threadgroup);
  o[i] = tg[l];
}
struct Pair { device float* p; threadgroup float* q; };
__attribute__((noinline)) float use_pair(thread const Pair& pr, int k) { return pr.p[k] + pr.q[k]; }
kernel void k_pair(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]], uint l [[thread_index_in_threadgroup]]) {
  threadgroup float tg[32];
  tg[l] = a[i];
  Pair pr{a, tg};
  a[i] = use_pair(pr, int(l));
}
__attribute__((noinline)) void bump(thread device float*& p, int k) { p += k; }
kernel void k_local(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) {
  device float* p = a + i;
  bump(p, 2);
  *p = 1.0f;
}
