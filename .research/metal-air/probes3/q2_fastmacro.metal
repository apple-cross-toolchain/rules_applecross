#include <metal_stdlib>
using namespace metal;
#ifdef __METAL_MAYBE_FAST_MATH__
#define HAVE_MAYBE 1
#else
#define HAVE_MAYBE 0
#endif
#ifdef __METAL_FAST_MATH__
#define HAVE_FAST 1
#else
#define HAVE_FAST 0
#endif
#ifdef __METAL_PRECISE_MATH__
#define HAVE_PRECISE 1
#else
#define HAVE_PRECISE 0
#endif
#ifdef __FAST_MATH__
#define HAVE_FM 1
#else
#define HAVE_FM 0
#endif
constant int probe_have[4] = { HAVE_MAYBE, HAVE_FAST, HAVE_PRECISE, HAVE_FM };
kernel void k_probe(device int *o [[buffer(0)]], uint i [[thread_position_in_grid]]) { o[i] = probe_have[i & 3]; }
kernel void k_sin_builtin(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = __metal_sin(a[i], __METAL_MAYBE_FAST_MATH__); }
kernel void k_sin_std(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = sin(a[i]); }
kernel void k_sin_fast(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = fast::sin(a[i]); }
kernel void k_sin_precise(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = precise::sin(a[i]); }
kernel void k_sin_builtin_fast(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = __metal_sin(a[i], __METAL_FAST_MATH__); }
kernel void k_sin_builtin_precise(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = __metal_sin(a[i], __METAL_PRECISE_MATH__); }
kernel void k_round_builtin(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = __metal_round(a[i], __METAL_MAYBE_FAST_MATH__); }
