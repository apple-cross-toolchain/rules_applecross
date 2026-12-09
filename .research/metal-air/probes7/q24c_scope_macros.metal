// the memory-scope macros MLX's fence.metal reads (with Metal internals enabled), -1 where not defined
#pragma METAL internals : enable
#include <metal_stdlib>
using namespace metal;
#ifndef __METAL_MEMORY_SCOPE_SYSTEM__
#define __METAL_MEMORY_SCOPE_SYSTEM__ -1
#endif
#ifndef __METAL_MEMORY_SCOPE_DEVICE__
#define __METAL_MEMORY_SCOPE_DEVICE__ -1
#endif
#ifndef __METAL_MEMORY_SCOPE_THREADGROUP__
#define __METAL_MEMORY_SCOPE_THREADGROUP__ -1
#endif
#ifndef __METAL_MEMORY_SCOPE_SIMDGROUP__
#define __METAL_MEMORY_SCOPE_SIMDGROUP__ -1
#endif
#ifndef __METAL_MEMORY_SCOPE_THREAD__
#define __METAL_MEMORY_SCOPE_THREAD__ -1
#endif
kernel void k(device int *o [[buffer(0)]]) {
  o[0] = __METAL_MEMORY_SCOPE_SYSTEM__; o[1] = __METAL_MEMORY_SCOPE_DEVICE__; o[2] = __METAL_MEMORY_SCOPE_THREADGROUP__;
  o[3] = __METAL_MEMORY_SCOPE_SIMDGROUP__; o[4] = __METAL_MEMORY_SCOPE_THREAD__;
}
