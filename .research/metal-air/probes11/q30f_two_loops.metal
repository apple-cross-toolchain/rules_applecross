// two counted loops in sequence, the second reading what the first wrote
#include <metal_stdlib>
using namespace metal;
kernel void k(device float* o [[buffer(0)]], const device float* a [[buffer(1)]], constant int& n [[buffer(2)]], uint t [[thread_position_in_grid]]) {
  float s = 0, p = 1;
  for (int i = 0; i < n; i++) s += a[t + i];
  for (int i = 0; i < n; i++) p *= s + a[t + i];
  o[t] = p;
}
