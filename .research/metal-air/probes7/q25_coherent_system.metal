// a buffer declared `volatile coherent(system) device uint *`: its loads and stores
#pragma METAL internals : enable
#include <metal_stdlib>
using namespace metal;
kernel void k(volatile coherent(system) device uint * p [[buffer(0)]], constant uint &v [[buffer(1)]], uint i [[thread_position_in_grid]]) {
  p[i] = p[i] + v;
  if (p[0] >= v) { p[1] = v; }
}
