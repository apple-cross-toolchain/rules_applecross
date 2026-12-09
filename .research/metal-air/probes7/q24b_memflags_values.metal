// mem_flags as integers
#include <metal_stdlib>
using namespace metal;
kernel void k(device int *o [[buffer(0)]]) {
  o[0] = (int)mem_flags::mem_none; o[1] = (int)mem_flags::mem_device; o[2] = (int)mem_flags::mem_threadgroup; o[3] = (int)mem_flags::mem_texture;
  o[4] = (int)(mem_flags::mem_device | mem_flags::mem_threadgroup);
}
