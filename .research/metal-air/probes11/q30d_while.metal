// a while loop
#include <metal_stdlib>
using namespace metal;
kernel void k(device int* o [[buffer(0)]], const device int* a [[buffer(1)]], uint t [[thread_position_in_grid]]) {
  int x = a[t], c = 0;
  while (x > 1) { x = (x & 1) ? 3 * x + 1 : x / 2; c++; }
  o[t] = c;
}
