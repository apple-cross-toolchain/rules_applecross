// an if/else on scalars, then a counted loop
#include <metal_stdlib>
using namespace metal;
kernel void k(device float* o [[buffer(0)]], const device float* a [[buffer(1)]], constant int& n [[buffer(2)]], uint t [[thread_position_in_grid]]) {
  float b;
  if (int(t) < n) { b = a[t]; } else { b = 1.0f; }
  float s = 0;
  for (int i = 0; i < 4; i++) s += b * a[t + i];
  o[t] = s;
}
