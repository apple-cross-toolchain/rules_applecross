#include <metal_stdlib>
using namespace metal;

constant bool use_square [[function_constant(0)]];

kernel void scale(device float *data [[buffer(0)]], constant float &factor [[buffer(1)]], uint i [[thread_position_in_grid]]) {
    data[i] = (use_square ? data[i] * data[i] : data[i]) * factor;
}

// One template written through a threadgroup pointer and through a thread one: two instances that are one
// function in flat codegen, whose thread caller must not cast its array to threadgroup memory (metal_test.py).
template <typename P>
void fill(P out, float v) {
    for (int k = 0; k < 4; k++) {
        out[k] = v * float(k);
    }
}

kernel void fillShared(device float *data [[buffer(0)]], uint i [[thread_position_in_grid]], uint l [[thread_index_in_threadgroup]]) {
    threadgroup float shared[64];
    fill(shared + 4 * (l & 15), data[i]);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    data[i] = shared[l & 63];
}

kernel void fillLocal(device float *data [[buffer(0)]], uint i [[thread_position_in_grid]]) {
    float local[4];
    fill(local, data[i]);
    data[i] = local[0] + local[1] + local[2] + local[3];
}

struct VertexIn {
    float2 position [[attribute(0)]];
    float2 uv [[attribute(1)]];
};

struct VertexOut {
    float4 position [[position]];
    float2 uv;
};

vertex VertexOut quadVertex(VertexIn in [[stage_in]]) {
    VertexOut out;
    out.position = float4(in.position, 0, 1);
    out.uv = in.uv;
    return out;
}

fragment float4 textured(VertexOut in [[stage_in]], texture2d<float> image [[texture(0)]], sampler s [[sampler(0)]]) {
    return image.sample(s, in.uv);
}
