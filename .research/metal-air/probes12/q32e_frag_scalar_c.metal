// q32d with one accumulator, no arrays
#include <metal_stdlib>
using namespace metal;
typedef vec<float, 2> frag;
struct Frag {
  static __attribute__((always_inline)) void mma(thread frag& D, thread frag& a, thread frag& b, thread frag& C) {
    simdgroup_matrix<float, 8, 8> A_mat, B_mat, C_mat, D_mat;
    reinterpret_cast<thread frag&>(A_mat.thread_elements()) = a;
    reinterpret_cast<thread frag&>(B_mat.thread_elements()) = b;
    reinterpret_cast<thread frag&>(C_mat.thread_elements()) = C;
    simdgroup_multiply_accumulate(D_mat, A_mat, B_mat, C_mat);
    D = reinterpret_cast<thread frag&>(D_mat.thread_elements());
  }
};
kernel void k(device frag* out [[buffer(0)]], const device frag* x [[buffer(1)]], constant int& n [[buffer(2)]], uint sl [[thread_index_in_simdgroup]]) {
  frag C = frag(0);
  for (int k = 0; k < n; k++) {
    frag b = x[k * 32 + sl];
    frag a = frag(float(k), 1.0f);
    Frag::mma(C, a, b, C);
  }
  out[sl] = C;
}
