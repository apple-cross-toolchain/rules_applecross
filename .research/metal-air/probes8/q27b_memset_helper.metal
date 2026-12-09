// the same array in a helper the kernel calls (inlined)
#include <metal_stdlib>
using namespace metal;
float helper(const device float *x, uint i) {
  float r[8] = {0};
  for (int k = 0; k < 8; k++) r[(k * 3 + i) & 7] += x[i + k];
  return r[i & 7];
}
kernel void k(const device float *x [[buffer(0)]], device float *y [[buffer(1)]], uint i [[thread_position_in_grid]]) {
  y[i] = helper(x, i);
}
