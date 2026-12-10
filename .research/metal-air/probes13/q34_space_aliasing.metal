#include <metal_stdlib>
using namespace metal;
// two loads of the same address, a store between them into another space
__attribute__((noinline)) float a_thread(const device float* x, thread float* t) { float a = x[0]; t[0] = 1.0f; return a + x[0]; }
__attribute__((noinline)) float a_tg(const device float* x, threadgroup float* t) { float a = x[0]; t[0] = 1.0f; return a + x[0]; }
__attribute__((noinline)) float a_dev(const device float* x, device float* t) { float a = x[0]; t[0] = 1.0f; return a + x[0]; }
__attribute__((noinline)) float b_const(constant float* c, device float* t) { float a = c[0]; t[0] = 1.0f; return a + c[0]; }
__attribute__((noinline)) float b_tg(threadgroup float* g, device float* t) { float a = g[0]; t[0] = 1.0f; return a + g[0]; }
__attribute__((noinline)) float b_thread(thread float* p, device float* t) { float a = p[0]; t[0] = 1.0f; return a + p[0]; }
__attribute__((noinline)) float c_tgthr(threadgroup float* g, thread float* t) { float a = g[0]; t[0] = 1.0f; return a + g[0]; }
template <typename P, typename Q> __attribute__((noinline)) float g_gen(P x, Q t) { float a = x[0]; t[0] = 1.0f; return a + x[0]; }
[[kernel]] void k(device float* x [[buffer(0)]], device float* y [[buffer(1)]], constant float* c [[buffer(2)]], uint t [[thread_position_in_grid]], uint l [[thread_index_in_threadgroup]]) {
  threadgroup float g[64]; float th[8]; th[t & 7] = x[t];
  g[l] = x[t]; threadgroup_barrier(mem_flags::mem_threadgroup);
  y[t] = a_thread(x, th) + a_tg(x, g) + a_dev(x, y) + b_const(c, y) + b_tg(g, y) + b_thread(th, y) + c_tgthr(g, th) + g_gen((const device float*)x, (thread float*)th);
}
