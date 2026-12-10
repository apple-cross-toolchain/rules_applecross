// the same fixed-trip loop with no if/else before it
#include <metal_stdlib>
using namespace metal;
kernel void k(device float* o [[buffer(0)]], const device float* a [[buffer(1)]], uint t [[thread_position_in_grid]]) {
  float v[4];
  for (int i = 0; i < 4; i++) v[i] = a[t + i];
  float m = -INFINITY;
  for (int i = 0; i < 4; i++) m = (m < v[i]) ? v[i] : m;
  o[t] = m;
}
