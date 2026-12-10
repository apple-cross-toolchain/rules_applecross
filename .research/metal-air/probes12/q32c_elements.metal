// element writes through thread_elements()[i] (MLX's mma.h line 259 and gated_delta_update)
#include <metal_stdlib>
using namespace metal;
kernel void k(device float* out [[buffer(0)]], const device float* a [[buffer(1)]], constant int& n [[buffer(2)]], uint sl [[thread_index_in_simdgroup]]) {
  simdgroup_matrix<float, 8, 8> Am, Cm = make_filled_simdgroup_matrix<float, 8, 8>(0.0f);
  for (int i = 0; i < n; i++) {
    Am.thread_elements()[0] = a[i * 64 + sl * 2];
    Am.thread_elements()[1] = a[i * 64 + sl * 2 + 1];
    simdgroup_multiply_accumulate(Cm, Am, Am, Cm);
  }
  out[sl * 2] = Cm.thread_elements()[0];
  out[sl * 2 + 1] = Cm.thread_elements()[1];
}
