#include <metal_stdlib>
using namespace metal;
__attribute__((noinline)) uint a_rec(uint x, uint n) { uint s = 0; for (uint k = 2; k <= n; k <<= 1) s += x % k; return s; }
__attribute__((noinline)) uint b_phi(uint x, bool c) { uint k; if (c) k = 4; else k = 16; return x % k; }
__attribute__((noinline)) uint c_shl(uint x, uint n) { return x % (1u << n); }
__attribute__((noinline)) uint d_sel(uint x, bool c) { return x % (c ? 4u : 16u); }
[[kernel]] void k(device uint* x [[buffer(0)]], constant uint& n [[buffer(1)]], uint t [[thread_position_in_grid]]) {
  x[t] = a_rec(x[t], n) + b_phi(x[t+1], t & 1) + c_shl(x[t+2], n) + d_sel(x[t+3], t & 2);
}
