// control: the invariant offset known non-negative (a zero-extended uint)
#include <metal_stdlib>
using namespace metal;
kernel void k(device float* out [[buffer(0)]], const device float* in [[buffer(1)]], constant uint& a [[buffer(2)]], constant int& n [[buffer(3)]], uint tid [[thread_position_in_grid]]) {
  float s = 0;
  for (int i = 0; i < n; i++) {
    const device float* p = in + i * n;
    s += p[a];
  }
  out[tid] = s;
}
