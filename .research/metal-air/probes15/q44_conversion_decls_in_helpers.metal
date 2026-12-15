#include <metal_stdlib>
using namespace metal;
// q44: a conversion inside a helper template the kernels inline
template <typename U, typename T> U cast_to(T x) { return static_cast<U>(x); }
inline float plain_helper(int x) { return float(x); }
template <typename T, typename U>
[[kernel]] void t_copy(device const T *a [[buffer(0)]], device U *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = cast_to<U>(a[i]); }
template [[host_name("t_bool_half")]] [[kernel]] decltype(t_copy<bool, half>) t_copy<bool, half>;
kernel void a_plain(device const float *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = a[i] * 2.0f; }
template [[host_name("t_uchar_float")]] [[kernel]] decltype(t_copy<uchar, float>) t_copy<uchar, float>;
kernel void b_helper(device const int *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = plain_helper(a[i]); }
kernel void c_direct(device const uint *a [[buffer(0)]], device half *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = cast_to<half>(a[i]); }
kernel void d_plain(device const float *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = a[i] * 3.0f; }
