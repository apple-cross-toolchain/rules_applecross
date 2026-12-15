#include <metal_stdlib>
using namespace metal;
// q42: half -> bool in more contexts
kernel void d_if(device const half *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { if (a[i]) o[i] = 1.0f; }
kernel void d_or(device const half *a [[buffer(0)]], device const bool *b [[buffer(1)]], device bool *o [[buffer(2)]], uint i [[thread_position_in_grid]]) { o[i] = b[i] || a[i]; }
kernel void d_notnot(device const half *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = !!a[i]; }
kernel void d_notif(device const half *a [[buffer(0)]], device float *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { if (!a[i]) o[i] = 1.0f; }
kernel void d_notbf(device const bfloat *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = !a[i]; }
kernel void d_hlocal(device const half *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { half h = a[i] * a[i]; o[i] = bool(h); }
kernel void d_hcmp(device const half *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = a[i] != 0; }
kernel void d_hnotf(device const float *a [[buffer(0)]], device bool *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = !a[i]; }
kernel void d_while(device const half *a [[buffer(0)]], device int *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { int n = 0; while (a[i + n]) n++; o[i] = n; }
kernel void d_tern(device const half *a [[buffer(0)]], device half *o [[buffer(1)]], uint i [[thread_position_in_grid]]) { o[i] = !a[i] ? a[i] : half(2); }
