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

// Packed vectors as MSL has them: lanes and swizzles read and written, a vector assigned, arithmetic
// and conditionals with either.
kernel void packedLanes(device packed_float3 *points [[buffer(0)]], device packed_half4 *colors [[buffer(1)]], constant float3 &offset [[buffer(2)]], uint i [[thread_position_in_grid]]) {
    points[i].xy = points[i].yx * 2.0f;
    points[i].z += offset.z;
    points[i] = select(points[i] + offset, offset, isnormal(offset));
    colors[i] = half4(half3(points[i]), colors[i].a);
    // (fast math says a computed value is never infinite; the compare stays, as Xcode's: metal_test.py)
    colors[i].r = colors[i].g == HUGE_VALH ? 1.0h : colors[i].b;
    // a packed vector on either side of a conditional
    float3 first = i > 2 ? points[i] : offset, second = i > 2 ? offset : points[i];
    points[i + 1] = first - second;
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
