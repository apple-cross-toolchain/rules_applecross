// nested counted loops
#include <metal_stdlib>
using namespace metal;
kernel void k(device float* o [[buffer(0)]], const device float* a [[buffer(1)]], constant int& n [[buffer(2)]], constant int& m [[buffer(3)]], uint t [[thread_position_in_grid]]) {
  float s = 0;
  for (int i = 0; i < n; i++)
    for (int j = 0; j < m; j++) s += a[t + i * m + j];
  o[t] = s;
}
