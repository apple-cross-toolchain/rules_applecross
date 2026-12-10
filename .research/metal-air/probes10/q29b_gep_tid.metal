// the invariant offset from the thread position, as MLX's depthwise_conv_2d has it
#include <metal_stdlib>
using namespace metal;
kernel void k(device float* out [[buffer(0)]], const device float* in [[buffer(1)]], constant int& n [[buffer(2)]], uint3 lid [[thread_position_in_threadgroup]], uint tid [[thread_position_in_grid]]) {
  float s = 0;
  int w = lid.x * 8;
  for (int i = 0; i < n; i++) {
    const device float* p = in + i * n;
    s += p[w];
  }
  out[tid] = s;
}
