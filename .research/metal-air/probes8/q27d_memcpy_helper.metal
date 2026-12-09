// the same copy in a helper the kernel calls (inlined)
#include <metal_stdlib>
using namespace metal;
struct S { float4 a; float4 b; int c[6]; };
void copy_in(threadgroup S *t, const device S *x, uint i, uint l) { t[l & 3] = x[i]; }
kernel void k(const device S *x [[buffer(0)]], device float *y [[buffer(1)]], uint i [[thread_position_in_grid]], uint l [[thread_position_in_threadgroup]]) {
  threadgroup S t[4];
  copy_in(t, x, i, l);
  threadgroup_barrier(mem_flags::mem_threadgroup);
  y[i] = t[(l + 1) & 3].a.x + float(t[(l + 2) & 3].c[i % 6]);
}
