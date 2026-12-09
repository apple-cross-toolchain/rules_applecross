// a zero-initialised local array written in the kernel itself (no inlining)
#include <metal_stdlib>
using namespace metal;
kernel void k(const device float *x [[buffer(0)]], device float *y [[buffer(1)]], uint i [[thread_position_in_grid]]) {
  float r[8] = {0};
  for (int k = 0; k < 8; k++) r[(k * 3 + i) & 7] += x[i + k];
  y[i] = r[i & 7];
}
