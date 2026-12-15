#include <metal_stdlib>
using namespace metal;
// q43: where a conversion's declaration goes: plain kernels vs explicitly instantiated template kernels
kernel void a_plain(device const int *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = float(a[i]); }
template <typename T, typename U>
[[kernel]] void t_copy(device const T *a [[buffer(0)]], device U *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = static_cast<U>(a[i]); }
template [[host_name("t_bool_half")]] [[kernel]] decltype(t_copy<bool, half>) t_copy<bool, half>;
template [[host_name("t_uchar_float")]] [[kernel]] decltype(t_copy<uchar, float>) t_copy<uchar, float>;
kernel void b_plain(device const uint *a [[buffer(0)]], device half *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = half(a[i]); }
template [[host_name("t_short_float")]] [[kernel]] decltype(t_copy<short, float>) t_copy<short, float>;
kernel void c_plain(device const float *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = a[i] * 2.0f; }
