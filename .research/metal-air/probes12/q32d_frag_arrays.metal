// MLX's qmv_mma shape: a static mma helper taking fragments by reference, called on arrays of fragments in unrolled loops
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
  frag C[2][1];
  for (short t = 0; t < 2; t++) C[t][0] = frag(0);
  for (int k = 0; k < n; k++) {
    frag b[4][1];
#pragma clang loop unroll(full)
    for (short i = 0; i < 4; i++) b[i][0] = x[k * 128 + i * 32 + sl];
#pragma clang loop unroll(full)
    for (short t = 0; t < 2; t++) {
#pragma clang loop unroll(full)
      for (short i = 0; i < 4; i++) {
        frag a = frag(float(i), float(t));
        Frag::mma(C[t][0], a, b[i][0], C[t][0]);
      }
    }
  }
  out[sl] = C[0][0] + C[1][0];
}
