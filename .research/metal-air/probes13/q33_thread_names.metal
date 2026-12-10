#include <metal_stdlib>
using namespace metal;
__attribute__((noinline)) float n1(const device float* x, thread float* t) { t[0] = x[0]; return x[1]; }
template <typename T> __attribute__((noinline)) T t1(const device T* x, thread T* t) { t[0] = x[0]; return x[1]; }
template <typename T> __attribute__((noinline)) T t2(const device T* x, thread float* t) { t[0] = x[0]; return x[1]; }
template <typename T, typename U> __attribute__((noinline)) U t3(const device T* x, thread U* t) { t[0] = x[0]; return x[1]; }
template <int N> __attribute__((noinline)) float t4(const device float* x, thread float* t) { t[N] = x[0]; return x[1]; }
template <typename T> __attribute__((noinline)) T t5(const device T* x, thread T& r) { r = x[0]; return x[1]; }
__attribute__((noinline)) float n2(const device float* x, thread float& r) { r = x[0]; return x[1]; }
[[kernel]] void k(device float* x [[buffer(0)]], device float* y [[buffer(1)]], uint t [[thread_position_in_grid]]) {
  float th[8]; float r;
  y[t] = n1(x, th) + t1<float>(x, th) + t2<float>(x, th) + t3<float, float>(x, th) + t4<3>(x, th) + t5<float>(x, r) + n2(x, r) + t1(x, th);
}
