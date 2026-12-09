// a bool raised to a bool power by squaring (MLX's integral Power with T = bool), in a helper the kernel inlines
#include <metal_stdlib>
using namespace metal;
template <typename T> T ipow(T base, T exp) {
  T res = 1;
  while (exp) {
    if (exp & 1) { res *= base; }
    exp >>= 1;
    base *= base;
  }
  return res;
}
kernel void k(device const bool* a [[buffer(0)]], device const bool* b [[buffer(1)]], device bool* c [[buffer(2)]], uint i [[thread_position_in_grid]]) { c[i] = ipow(a[0], b[0]); }
