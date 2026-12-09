// __METAL_VERSION__ for the target
#include <metal_stdlib>
kernel void k(device int *o [[buffer(0)]]) { o[0] = __METAL_VERSION__; }
