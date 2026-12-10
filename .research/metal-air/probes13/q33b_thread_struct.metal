#include <metal_stdlib>
using namespace metal;
struct St { float a; int b; };
__attribute__((noinline)) float g5(thread const St& s) { return s.a + s.b; }
__attribute__((noinline)) float g6(thread St* s) { return s->a; }
template <typename T> __attribute__((noinline)) float g8(thread const T& s) { return s.a; }
__attribute__((noinline)) float g9(thread float2& v) { return v.x; }
__attribute__((noinline)) float g10(device const St& s) { return s.a; }
[[kernel]] void k(device St* x [[buffer(0)]], device float* y [[buffer(1)]], uint t [[thread_position_in_grid]]) {
  St s = x[t]; float2 v = float2(s.a, 1);
  y[t] = g5(s) + g6(&s) + g8(s) + g9(v) + g10(x[t]);
}
