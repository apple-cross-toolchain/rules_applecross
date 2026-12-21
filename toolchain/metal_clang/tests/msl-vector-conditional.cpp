// msl-vector-conditional.patch's rule, checked with clang's -verify by check.sh: with -fmsl-semantics (the "msl"
// diagnostics) and without it, as ordinary C++ (the "cxx" ones).
typedef float float3 __attribute__((ext_vector_type(3)));
struct packed3 { float e[3]; packed3() = default; packed3(float3 v); operator float3() const; };

// a packed vector and a vector, in both orders: a vector
float3 packed_first(bool c, const packed3 &p, float3 v) { return c ? p : v; } // cxx-error {{conditional expression is ambiguous}}
float3 vector_first(bool c, const packed3 &p, float3 v) { return c ? v : p; } // cxx-error {{conditional expression is ambiguous}}
static_assert(__is_same(decltype(true ? packed3() : float3()), float3), ""); // cxx-error {{conditional expression is ambiguous}}
static_assert(__is_same(decltype(true ? float3() : packed3()), float3), ""); // cxx-error {{conditional expression is ambiguous}}

// as in C++: two of one type, a class that converts one way only, and two classes that convert to each other
packed3 both_packed(bool c, const packed3 &p, const packed3 &q) { return c ? p : q; }
struct one_way { operator float3() const; };
float3 one(bool c, one_way o, float3 v) { return c ? o : v; }
struct a_t;
struct b_t { b_t(); b_t(const a_t &); };
struct a_t { a_t(); a_t(const b_t &); };
void classes(bool c, a_t a, b_t b) { (void)(c ? a : b); } // msl-error {{conditional expression is ambiguous}} cxx-error {{conditional expression is ambiguous}}
