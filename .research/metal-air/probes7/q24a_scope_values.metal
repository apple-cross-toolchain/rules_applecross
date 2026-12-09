// thread_scope's enumerators as integers
#include <metal_stdlib>
using namespace metal;
kernel void k(device int *o [[buffer(0)]]) {
  o[0] = (int)thread_scope_thread; o[1] = (int)thread_scope_simdgroup; o[2] = (int)thread_scope_threadgroup; o[3] = (int)thread_scope_device;
}
