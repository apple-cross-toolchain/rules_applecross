// msl-semantics.patch: explicit half <-> bfloat casts, compiled with -fmsl-semantics (tests/check.sh).
typedef _Float16 half;
typedef __bf16 bfloat;
bfloat h2b_static(half h) { return static_cast<bfloat>(h); }
bfloat h2b_cstyle(half h) { return (bfloat)h; }
bfloat h2b_functional(half h) { return bfloat(h); }
half b2h_static(bfloat b) { return static_cast<half>(b); }
half b2h_cstyle(bfloat b) { return (half)b; }
