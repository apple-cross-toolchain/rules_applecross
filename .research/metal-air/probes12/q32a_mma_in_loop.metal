// MLX's steel mma.h pattern: fragments into simdgroup matrices through thread_elements, matrices declared in the loop
#include <metal_stdlib>
using namespace metal;
typedef vec<float, 2> frag;
kernel void k(device frag* out [[buffer(0)]], const device frag* a [[buffer(1)]], const device frag* b [[buffer(2)]], constant int& n [[buffer(3)]], uint sl [[thread_index_in_simdgroup]]) {
  frag C = 0;
  for (int i = 0; i < n; i++) {
    frag A = a[i * 32 + sl], B = b[i * 32 + sl];
    simdgroup_matrix<float, 8, 8> Am, Bm, Cm, Dm;
    reinterpret_cast<thread frag&>(Am.thread_elements()) = A;
    reinterpret_cast<thread frag&>(Bm.thread_elements()) = B;
    reinterpret_cast<thread frag&>(Cm.thread_elements()) = C;
    simdgroup_multiply_accumulate(Dm, Am, Bm, Cm);
    C = reinterpret_cast<thread frag&>(Dm.thread_elements());
  }
  out[sl] = C;
}
