// a struct copied from device memory to threadgroup memory in the kernel itself
#include <metal_stdlib>
using namespace metal;
struct S { float4 a; float4 b; int c[6]; };
kernel void k(const device S *x [[buffer(0)]], device float *y [[buffer(1)]], uint i [[thread_position_in_grid]], uint l [[thread_position_in_threadgroup]]) {
  threadgroup S t[4];
  t[l & 3] = x[i];
  threadgroup_barrier(mem_flags::mem_threadgroup);
  y[i] = t[(l + 1) & 3].a.x + float(t[(l + 2) & 3].c[i % 6]);
}
