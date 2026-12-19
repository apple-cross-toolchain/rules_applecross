// msl-bool-vectors.patch: MSL's bool vectors, compiled with and without -fmsl-semantics (tests/check.sh; -DMSL
// with the flag). With it a bool vector has a byte per lane in memory, as a char vector does, and a comparison or
// logical operator on vectors gives a bool vector; without it clang's rules stand (lanes packed as bits, a signed
// integer mask from a comparison).
typedef bool bool2 __attribute__((ext_vector_type(2)));
typedef bool bool3 __attribute__((ext_vector_type(3)));
typedef bool bool4 __attribute__((ext_vector_type(4)));
typedef float float4 __attribute__((ext_vector_type(4)));
typedef int int4 __attribute__((ext_vector_type(4)));
typedef char char4 __attribute__((ext_vector_type(4)));

#ifdef MSL
static_assert(sizeof(bool2) == 2 && alignof(bool2) == 2, "");
static_assert(sizeof(bool3) == 4 && alignof(bool3) == 4, "");
static_assert(sizeof(bool4) == 4 && alignof(bool4) == 4, "");
static_assert(__is_same(decltype(float4() > float4()), bool4), "");
static_assert(__is_same(decltype(!int4()), bool4), "");
static_assert(__is_same(decltype(int4() && int4()), bool4), "");
struct S { bool2 a; bool3 b; char c; bool4 d; };
static_assert(sizeof(S) == 16 && __builtin_offsetof(S, b) == 4 && __builtin_offsetof(S, d) == 12, "");
#else
typedef bool bool16 __attribute__((ext_vector_type(16)));
static_assert(sizeof(bool16) == 2, "");  // clang's: a bit per lane
static_assert(__is_same(decltype(float4() > float4()), int4), "");
#ifndef CXX_IR
bool4 no_and(bool4 a, bool4 b) { return a && b; }  // cxx-error {{invalid operands to binary expression}}
bool no_lane(bool4 a) { return a.y; }  // cxx-error {{illegal vector component name}}
#endif
// IR without the flag (check.sh): clang's own forms
bool4 cxx_load4(const bool4 *p) { return *p; }
int4 cxx_cmp(float4 x, float4 y) { return x > y; }
#endif
// msl-no-diagnostics

#ifdef MSL
// IR (with -fmsl-semantics): each a function of its own for check.sh's greps
bool4 cmp(float4 x, float4 y) { return x > y; }
bool4 load4(const bool4 *p) { return *p; }
void store4(bool4 *p, bool4 b) { *p = b; }
bool3 load3(const bool3 *p) { return *p; }
void store3(bool3 *p, bool3 b) { *p = b; }
bool lane(const bool4 *p) { return (*p).y; }
void set_lane(bool4 *p, bool v) { (*p).z = v; }
bool2 swizzle(const bool4 *p) { return (*p).wx; }
void set_swizzle(bool4 *p, bool2 v) { (*p).yw = v; }
bool2 rvalue_swizzle(bool4 a, bool4 b) { return (a && b).zy; }
bool4 ops(bool4 a, bool4 b) { return !a || (a == b) || (a ^ b); }
bool subscript(bool4 a, int i) { return a[i]; }
bool mem_subscript(const bool4 *p, int i) { return (*p)[i]; }
void set_subscript(bool4 *p, int i, bool v) { (*p)[i] = v; }
float4 select(bool4 c, float4 a, float4 b) { return c ? b : a; }
#endif
