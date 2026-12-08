// msl-semantics.patch's rules, checked with clang's -verify by build.sh on every host: with -fmsl-semantics
// (the "msl" diagnostics) and without it, as ordinary C++ (the "cxx" ones), which the patch must leave as it
// was. The cases are those of the probes in the patch header (q19, q20 and q22 a-r): what Xcode's compiler
// accepts and rejects.
//
//   clang-15 -cc1 -triple spir64 -std=c++17 -fsyntax-only -fmsl-semantics -verify=msl msl-semantics.cpp
//   clang-15 -cc1 -triple spir64 -std=c++17 -fsyntax-only -verify=cxx msl-semantics.cpp

typedef float float2 __attribute__((ext_vector_type(2)));
typedef float float3 __attribute__((ext_vector_type(3)));
typedef float float4 __attribute__((ext_vector_type(4)));
typedef int int2 __attribute__((ext_vector_type(2)));
typedef unsigned uint2 __attribute__((ext_vector_type(2)));
typedef unsigned uint3 __attribute__((ext_vector_type(3)));
typedef _Float16 half;
typedef _Float16 half4 __attribute__((ext_vector_type(4)));
typedef __bf16 bfloat;
template <class T, int N> using vec = T __attribute__((ext_vector_type(N)));

// q22a: a uint3 from three uints
unsigned fa(uint3 e); // cxx-note {{candidate function not viable}}
unsigned ta(unsigned x, unsigned y, unsigned z) { return fa({2 * x, y, z}); } // cxx-error {{no matching function}}

// q22b: a float4 from four floats
float fb(float4 v); // cxx-note {{candidate function not viable}}
float tb(float a) { return fb({a, 1.0f, a, 2.0f}); } // cxx-error {{no matching function}}

// q22c: int constants convert, an int variable narrows
float fc(float4 v); // cxx-note {{candidate function not viable}}
float tc(int n) { return fc({1, 2, n, 4}); } // msl-error {{non-constant-expression cannot be narrowed from type 'int' to 'float'}} msl-note {{insert an explicit cast}} cxx-error {{no matching function}}

// q22d, q22e: fewer or more elements than the vector
float fd(float4 v); // msl-note {{candidate function not viable}} cxx-note {{candidate function not viable}}
float td(float a) { return fd({a, 2.0f}); } // msl-error {{no matching function}} cxx-error {{no matching function}}
float fe(float2 v); // msl-note {{candidate function not viable}} cxx-note {{candidate function not viable}}
float te(float a) { return fe({a, 2.0f, 3.0f}); } // msl-error {{no matching function}} cxx-error {{no matching function}}

// q22f, q22g: a vector or a list as an element
float ff(float4 v); // msl-note {{candidate function not viable}} cxx-note {{candidate function not viable}}
float tf(float2 w, float a) { return ff({w, a, 2.0f}); } // msl-error {{no matching function}} cxx-error {{no matching function}}
float fg(float4 v); // msl-note {{candidate function not viable}} cxx-note {{candidate function not viable}}
float tg(float a) { return fg({{a, 1.0f}, a, 2.0f}); } // msl-error {{no matching function}} cxx-error {{no matching function}}
float fg3(float3 v); // msl-note 2 {{candidate function not viable}} cxx-note 2 {{candidate function not viable}}
float tg3(float2 w, float a) { return fg3({w, a, a}) + fg3({{a}, a, a}); } // msl-error {{no matching function}} cxx-error {{no matching function}} msl-error {{no matching function}} cxx-error {{no matching function}}

// q22h, q22i: narrowing, constant and not (Xcode warns on 1.5f too)
int fh(int2 v); // cxx-note {{candidate function not viable}}
int th() { return fh({1.5f, 2.0f}); } // msl-warning {{changes value from 1.5 to 1}} msl-error 2 {{type 'float' cannot be narrowed to 'int'}} msl-note 2 {{insert an explicit cast}} cxx-error {{no matching function}}
unsigned fi(uint2 v); // cxx-note {{candidate function not viable}}
unsigned ti(int a) { return fi({a, a + 1}); } // msl-error 2 {{non-constant-expression cannot be narrowed from type 'int' to 'unsigned int'}} msl-note 2 {{insert an explicit cast}} cxx-error {{no matching function}}

// q22j, q22k: overloads by width and by element type (the exact match wins)
float fj(float2 v); // cxx-note 2 {{candidate function not viable}}
float fj(float3 v); // cxx-note 2 {{candidate function not viable}}
float tj(float a) { return fj({a, 2.0f}) + fj({a, 2.0f, 3.0f}); } // cxx-error 2 {{no matching function}}
char (&fk(float2 v))[1]; // cxx-note {{candidate function not viable}}
char (&fk(int2 v))[2]; // cxx-note {{candidate function not viable}}
void tk(float a) { static_assert(sizeof(fk({a, 2.0f})) == 1, ""); } // cxx-error {{no matching function}}

// q22l: no deduction from a list
template <typename T> T fl(vec<T, 2> v); // msl-note {{couldn't infer template argument 'T'}} cxx-note {{couldn't infer template argument 'T'}}
float tl(float a) { return fl({a, 2.0f}); } // msl-error {{no matching function}} cxx-error {{no matching function}}

// q22m: float to half narrows
half fm(half4 v); // cxx-note {{candidate function not viable}}
half tm(float a) { return fm({a, 1.0f, a, 2.0f}); } // msl-error 2 {{non-constant-expression cannot be narrowed from type 'float' to '_Float16' in initializer list}} msl-note 2 {{insert an explicit cast}} cxx-error {{no matching function}}

// q22o, q22p: a single element, an empty list
float fo(float4 v); // msl-note {{candidate function not viable}}
float to(float a) { return fo({a}); } // msl-error {{no matching function}} (ordinary C++ splats the scalar)
float fp(float4 v); // msl-note {{candidate function not viable}}
float tp() { return fp({}); } // msl-error {{no matching function}}

// q22q: a constructor and a member function
struct S { float4 v; S(float4 x) : v(x) {} float g(float2 w) const { return v.x + w.y; } }; // cxx-note 0+ {{candidate}}
float tq(float a) { S s({a, 1.0f, 2.0f, 3.0f}); return s.g({a, 4.0f}); } // cxx-error {{no matching constructor}}

// q22r: a scalar from a one-element list (ordinary C++ in both modes; Xcode warns too)
float fr(float x);
float tr(float a) { return fr({a}); } // msl-warning {{braces around scalar initializer}} cxx-warning {{braces around scalar initializer}}

// q19, q20: half and bfloat convert explicitly, not implicitly
bfloat c1(half h) { return static_cast<bfloat>(h); } // cxx-error {{static_cast from 'half' (aka '_Float16') to 'bfloat' (aka '__bf16') is not allowed}}
half c2(bfloat b) { return static_cast<half>(b); } // cxx-error {{static_cast from 'bfloat' (aka '__bf16') to 'half' (aka '_Float16') is not allowed}}
bfloat c3(half h) { return (bfloat)h; } // cxx-error {{C-style cast from 'half' (aka '_Float16') to 'bfloat' (aka '__bf16') is not allowed}}
half c4(bfloat b) { return half(b); } // cxx-error {{functional-style cast from 'bfloat' (aka '__bf16') to 'half' (aka '_Float16') is not allowed}}
void c5(half h, bfloat &b) { b = h; } // msl-error {{assigning to 'bfloat' (aka '__bf16') from incompatible type 'half'}} cxx-error {{assigning to 'bfloat' (aka '__bf16') from incompatible type 'half'}}
