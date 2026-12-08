#include <metal_stdlib>
using namespace metal;
struct P { bfloat x; half y; float z; };
struct Q { bfloat4 v; bfloat s; };
kernel void k_struct(device const P *p [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = float(p[i].x) + float(p[i].y) + p[i].z; }
kernel void k_struct2(device const Q *q [[buffer(0)]], device float4 *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = float4(q[i].v) * float(q[i].s); }
kernel void k_array(device const bfloat *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { bfloat t[4]; for (int k = 0; k < 4; ++k) t[k] = a[i * 4 + k]; float s = 0; for (int k = 0; k < 4; ++k) s += float(t[k]); o[i] = s; }
template <typename T> T twice(T x) { return x + x; }
kernel void k_tmpl(device const bfloat *a [[buffer(0)]], device const half *h [[buffer(1)]], device float *o [[buffer(2)]], uint i [[thread_position_in_grid]]) { o[i] = float(twice(a[i])) + float(twice(h[i])); }
kernel void k_select(device const bfloat *a [[buffer(0)]], device const bfloat *b [[buffer(1)]], device bfloat *o [[buffer(2)]], uint i [[thread_position_in_grid]]) { o[i] = (i & 1) ? a[i] : b[i]; }
kernel void k_as_type(device const ushort *a [[buffer(0)]], device bfloat *b [[buffer(1)]], device ushort *c [[buffer(2)]], uint i [[thread_position_in_grid]]) { b[i] = as_type<bfloat>(a[i]); c[i] = as_type<ushort>(b[i]); }
