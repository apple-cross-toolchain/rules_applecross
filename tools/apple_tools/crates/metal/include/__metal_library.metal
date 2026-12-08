// The library functions a metallib carries a body for (Xcode links them into each
// module that calls one; the .air only declares them): frexp and the vector fract.
//
// Provenance: written from the public specifications alone —
//   frexp: IEEE 754-2019 binary32/binary16 formats (sign, biased exponent, trailing
//          significand), and the C standard's frexp contract the Metal Shading Language
//          Specification (section 6.5, "Math Functions") adopts: x = m * 2^e with
//          0.5 <= |m| < 1, and for a zero, an infinity or a NaN, e = 0 and m = x.
//   fract: Metal Shading Language Specification, section 6.5: fract(x) = fmin(x - floor(x),
//          0x1.fffffep-1f) (for half, 0x1.ffcp-1h).
// Xcode's own output serves only as a pass/fail measurement of the result; none of its
// IR is transcribed, templated or matched here. Where this can't match, it stays different.
//
// The names are those the .air declares (probes q1, q6, q7 of 2026-12-07):
// ___metal_<f>_<type>[_pthread<type>]. Compiled with the module's target when the metallib
// is linked (library.rs), as plain functions the inliner leaves alone.
#include <metal_stdlib>
using namespace metal;

#define __MSL_LIB __attribute__((noinline, used))

// binary32: 1 sign bit, 8 exponent bits (bias 127), 23 trailing significand bits.
// A significand with the exponent field 126 is in [0.5, 1).
__MSL_LIB extern "C" float ___metal_frexp_float_pthreadint32(float x, thread int *e) {
    int bits = as_type<int>(x);
    int field = (bits >> 23) & 0xff;
    if (field == 0xff) { *e = 0; return x; }                       // an infinity or a NaN
    if (field == 0) {
        if ((bits & 0x7fffffff) == 0) { *e = 0; return x; }        // a zero (either sign)
        // a subnormal: scaling by 2^24 is exact and makes it normal
        int scaled = as_type<int>(x * 0x1p24f);
        *e = ((scaled >> 23) & 0xff) - 126 - 24;
        return as_type<float>((scaled & (int)0x807fffff) | (126 << 23));
    }
    *e = field - 126;
    return as_type<float>((bits & (int)0x807fffff) | (126 << 23));
}

// binary16: 1 sign bit, 5 exponent bits (bias 15), 10 trailing significand bits.
// A significand with the exponent field 14 is in [0.5, 1).
__MSL_LIB extern "C" half ___metal_frexp_half_pthreadint32(half x, thread int *e) {
    short bits = as_type<short>(x);
    int field = (bits >> 10) & 0x1f;
    if (field == 0x1f) { *e = 0; return x; }
    if (field == 0) {
        if ((bits & 0x7fff) == 0) { *e = 0; return x; }
        // a subnormal: scaling by 2^11 is exact and makes it normal
        short scaled = as_type<short>(x * half(0x1p11f));
        *e = ((scaled >> 10) & 0x1f) - 14 - 11;
        return as_type<half>((short)((scaled & (short)0x83ff) | (14 << 10)));
    }
    *e = field - 14;
    return as_type<half>((short)((bits & (short)0x83ff) | (14 << 10)));
}

// the vectors, lane by lane
#define __MSL_LIB_FREXP_V(T, E, N, R, TN, EN)                                                      \
    __MSL_LIB extern "C" T ## N ___metal_frexp_v ## N ## TN ## _pthreadv ## N ## EN(T ## N x, thread E ## N *e) { \
        T ## N m;                                                                                  \
        E ## N k;                                                                                  \
        for (int i = 0; i < N; ++i) {                                                              \
            int ei;                                                                                \
            m[i] = R(x[i], &ei);                                                                   \
            k[i] = ei;                                                                             \
        }                                                                                          \
        *e = k;                                                                                    \
        return m;                                                                                  \
    }
__MSL_LIB_FREXP_V(float, int, 2, ___metal_frexp_float_pthreadint32, float, int32)
__MSL_LIB_FREXP_V(float, int, 3, ___metal_frexp_float_pthreadint32, float, int32)
__MSL_LIB_FREXP_V(float, int, 4, ___metal_frexp_float_pthreadint32, float, int32)
__MSL_LIB_FREXP_V(half, int, 2, ___metal_frexp_half_pthreadint32, half, int32)
__MSL_LIB_FREXP_V(half, int, 3, ___metal_frexp_half_pthreadint32, half, int32)
__MSL_LIB_FREXP_V(half, int, 4, ___metal_frexp_half_pthreadint32, half, int32)
#undef __MSL_LIB_FREXP_V

// fract(x) = fmin(x - floor(x), the largest value below 1), lane by lane (the int is
// the fast-math mode the stdlib passes; the result is the same)
#define __MSL_LIB_FRACT_V(T, N, TN, BELOW_ONE)                                                     \
    __MSL_LIB extern "C" T ## N ___metal_fract_v ## N ## TN(T ## N x, int) {                       \
        return fmin(x - floor(x), T ## N(BELOW_ONE));                                              \
    }
__MSL_LIB_FRACT_V(float, 2, float, 0x1.fffffep-1f)
__MSL_LIB_FRACT_V(float, 3, float, 0x1.fffffep-1f)
__MSL_LIB_FRACT_V(float, 4, float, 0x1.fffffep-1f)
__MSL_LIB_FRACT_V(half, 2, half, half(0x1.ffcp-1f))
__MSL_LIB_FRACT_V(half, 3, half, half(0x1.ffcp-1f))
__MSL_LIB_FRACT_V(half, 4, half, half(0x1.ffcp-1f))
#undef __MSL_LIB_FRACT_V
#undef __MSL_LIB

// a module needs an entry point for the pipeline; the linker takes the functions above
kernel void __msl_library_anchor(device float *o [[buffer(0)]]) { o[0] = 0.0f; }
