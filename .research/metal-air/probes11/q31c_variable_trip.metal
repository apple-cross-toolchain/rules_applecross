// q30b with the last loop's trip count a variable
#include <metal_stdlib>
using namespace metal;
kernel void k(device float* o [[buffer(0)]], const device float* a [[buffer(1)]], constant int& n [[buffer(2)]], uint t [[thread_position_in_grid]]) {
  float v[4];
  if (int(t) + 4 <= n) {
    for (int i = 0; i < 4; i++) v[i] = a[t + i];
  } else {
    for (int i = 0; i < 4; i++) v[i] = (int(t) + i < n) ? a[t + i] : 0.0f;
  }
  float m = -INFINITY;
  for (int i = 0; i < n % 4; i++) m = (m < v[i]) ? v[i] : m;
  o[t] = m;
}
