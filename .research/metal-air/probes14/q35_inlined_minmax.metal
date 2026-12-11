#include <metal_stdlib>
using namespace metal;
template <typename U> struct Mn { U operator()(U a, U b) const { return a < b ? a : b; } };
template <typename U, typename Op> U red(const device U* x, uint n) { Op op; U r = x[0]; for (uint i = 1; i < n; i++) r = op(r, x[i]); return r; }
inline uchar plain_min(uchar a, uchar b) { return a < b ? a : b; }
METAL_FUNC uchar ai_min(uchar a, uchar b) { return a < b ? a : b; }
__attribute__((noinline)) uchar ni_min(uchar a, uchar b) { return a < b ? a : b; }
[[kernel]] void k(device uchar* x [[buffer(0)]], device uchar* y [[buffer(1)]], constant uint& n [[buffer(2)]], uint t [[thread_position_in_grid]]) {
  y[t] = red<uchar, Mn<uchar>>(x + t, n);
  y[t+1] = x[t] < x[t+2] ? x[t] : x[t+2];
  y[t+2] = plain_min(x[t+3], x[t+4]);
  y[t+3] = ai_min(x[t+5], x[t+6]);
  y[t+4] = ni_min(x[t+7], x[t+8]);
  y[t+5] = min(x[t+9], x[t+10]);
}
