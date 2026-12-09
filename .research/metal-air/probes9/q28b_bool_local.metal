// bool locals and a bool loop variable in the kernel itself
#include <metal_stdlib>
using namespace metal;
kernel void k(device const bool* a [[buffer(0)]], device bool* c [[buffer(1)]], device int* n [[buffer(2)]], uint i [[thread_position_in_grid]]) {
  bool x = a[i];
  bool y = !x;
  int k = 0;
  while (x) { k += 1; x = y; }
  c[i] = x || y;
  n[i] = k;
}
