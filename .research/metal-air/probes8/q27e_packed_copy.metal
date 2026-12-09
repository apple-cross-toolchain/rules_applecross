// a struct holding a packed vector, copied and its fields read (struct-copy TBAA on the pieces)
#include <metal_stdlib>
using namespace metal;
struct P { packed_float3 p; int n; };
kernel void k(const device P *x [[buffer(0)]], device float *y [[buffer(1)]], uint i [[thread_position_in_grid]]) {
  P v = x[i];
  threadgroup P t[2];
  t[i & 1] = v;
  threadgroup_barrier(mem_flags::mem_threadgroup);
  P w = t[(i + 1) & 1];
  y[i] = w.p[1] + float(w.n);
}
