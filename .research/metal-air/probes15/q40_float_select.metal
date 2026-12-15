#include <metal_stdlib>
using namespace metal;
// float selects, each its own noinline function: metal::select, the conditional operator, fmax/min/clamp
__attribute__((noinline)) float s_sel(float a, float b, bool c) { return select(a, b, c); }
__attribute__((noinline)) float s_cond(float a, float b, bool c) { return c ? b : a; }
__attribute__((noinline)) float s_cmp(float a, float b) { return a < b ? b : a; }
__attribute__((noinline)) float s_zero(float x, uint w) { return select(0.0f, x, bool(w & 1)); }
__attribute__((noinline)) float s_condz(float x, uint w) { return bool(w & 1) ? x : 0.0f; }
__attribute__((noinline)) half s_selh(half a, half b, bool c) { return select(a, b, c); }
__attribute__((noinline)) float2 s_selv(float2 a, float2 b, bool2 c) { return select(a, b, c); }
__attribute__((noinline)) float s_max(float a, float b) { return max(a, b); }
[[kernel]] void k(device float* y [[buffer(0)]], device half* h [[buffer(1)]], uint t [[thread_position_in_grid]]) {
  float a = y[t], b = y[t + 1]; bool c = t & 1;
  float2 v = s_selv(float2(a, b), float2(b, a), bool2(c, !c));
  y[t] = s_sel(a, b, c) + s_cond(a, b, c) + s_cmp(a, b) + s_zero(a, t) + s_condz(b, t) + v.x + v.y + s_max(a, b);
  h[t] = s_selh(h[t], h[t + 1], c);
}
