#include <metal_stdlib>
using namespace metal;
kernel void k_r2(texture2d<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g); }
kernel void k_r2l(texture2d<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g, 1); }
kernel void k_r1(texture1d<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint g [[thread_position_in_grid]]) { o[g] = t.read(g); }
kernel void k_r3(texture3d<half, access::read> t [[texture(0)]], device half4 *o [[buffer(0)]], uint3 g [[thread_position_in_grid]]) { o[g.x] = t.read(g); }
kernel void k_r2a(texture2d_array<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g, 2); }
kernel void k_r1a(texture1d_array<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint g [[thread_position_in_grid]]) { o[g] = t.read(g, 1); }
kernel void k_rc(texturecube<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g, 3); }
kernel void k_rca(texturecube_array<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g, 3, 1); }
kernel void k_rms(texture2d_ms<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g, 1); }
kernel void k_rb(texture_buffer<float, access::read> t [[texture(0)]], device float4 *o [[buffer(0)]], uint g [[thread_position_in_grid]]) { o[g] = t.read(g); }
kernel void k_rd(depth2d<float, access::read> t [[texture(0)]], device float *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g); }
kernel void k_rdms(depth2d_ms<float, access::read> t [[texture(0)]], device float *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g, 1); }
kernel void k_rda(depth2d_array<float, access::read> t [[texture(0)]], device float *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g, 1); }
kernel void k_rdc(depthcube<float, access::read> t [[texture(0)]], device float *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g, 2); }
kernel void k_ru(texture2d<uint, access::read> t [[texture(0)]], device uint4 *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g); }
kernel void k_ri(texture2d<int, access::read> t [[texture(0)]], device int4 *o [[buffer(0)]], uint2 g [[thread_position_in_grid]]) { o[g.x] = t.read(g); }
