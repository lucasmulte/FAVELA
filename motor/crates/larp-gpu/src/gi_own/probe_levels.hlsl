// FAVELA (s28-gipreco, see `gi_own.rs`): what follows the filter for each screen probe of 8 x 8 directions, two probes a
// group: three smaller levels of its radiance, prefiltered for wider and wider lobes, and its nine spherical harmonics
// of three colours. What makes it short:
// - a level's texel looks at eight samples of a lobe around its own direction in the probe's frame. Which of the 64
//   directions a sample falls on, and its weight, depend on the texel and the sample alone: they are the tables here,
//   with samples on one direction added up;
// - a direction's tone weight is made once, by the thread that read it, not once a sample;
// - the harmonics' sums are taken in 32-bit floats and packed to halves once, at the end.

#define WORDS 5
#include "words.hlsl"

cbuffer FrameData : register(b128, space1) { uint4 frame[4096]; };
SamplerState nearest : register(s0, space0);

// By texel (16 of the first level, 4 of the second, 1 of the third): the directions (column * 8 + row) its
// samples fall on, a byte each, and their share.
static const uint2 SAMPLE_OF[21] = {
    uint2(0x0A000809u, 0x09090211u),
    uint2(0x11101819u, 0x19190021u),
    uint2(0x29302821u, 0x21212118u),
    uint2(0x29383139u, 0x39392832u),
    uint2(0x0A01020Bu, 0x0B0B0B04u),
    uint2(0x23121A1Bu, 0x1B1B1B0Bu),
    uint2(0x242A232Bu, 0x2B2B2B21u),
    uint2(0x323A3B33u, 0x33333834u),
    uint2(0x0D05040Cu, 0x0C0C070Bu),
    uint2(0x151D141Cu, 0x1C1C1E1Bu),
    uint2(0x2D2C2524u, 0x2424341Cu),
    uint2(0x3E3C343Du, 0x3D3D3B35u),
    uint2(0x070E0F06u, 0x06170D16u),
    uint2(0x160F171Eu, 0x1E1E1E27u),
    uint2(0x2E2F2627u, 0x27273F1Eu),
    uint2(0x3F363E37u, 0x373D2E35u),
    uint2(0x001B110Au, 0x04321814u),
    uint2(0x38233229u, 0x182E3B1Au),
    uint2(0x071C0D16u, 0x27110425u),
    uint2(0x3F242E35u, 0x3B0D272Bu),
    uint2(0x00362A1Cu, 0x1C1C1C27u),
};
static const float4 SAMPLE_WEIGHT[42] = {
    float4(0.261851535, 0.25594853, 0.12916295, 0.127558207), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.261851535, 0.25594853, 0.12916295, 0.127558207), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.389409742, 0.260184398, 0.124927082, 0.119821912), float4(0.105656865, 0.0, 0.0, 0.0),
    float4(0.387556201, 0.130243864, 0.12916295, 0.127558207), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.389409742, 0.260184398, 0.124927082, 0.119821912), float4(0.105656865, 0.0, 0.0, 0.0),
    float4(0.389409742, 0.25594853, 0.12916295, 0.119821912), float4(0.105656865, 0.0, 0.0, 0.0),
    float4(0.387556201, 0.257802072, 0.12916295, 0.119821912), float4(0.105656865, 0.0, 0.0, 0.0),
    float4(0.261851535, 0.25594853, 0.12916295, 0.127558207), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.261851535, 0.25594853, 0.12916295, 0.127558207), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.257802072, 0.25594853, 0.13160767, 0.12916295), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.257802072, 0.25594853, 0.13160767, 0.12916295), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.260184398, 0.257802072, 0.13160767, 0.124927082), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.25594853, 0.13160767, 0.130243864, 0.12916295), float4(0.127558207, 0.119821912, 0.105656865, 0.0),
    float4(0.389409742, 0.260184398, 0.124927082, 0.119821912), float4(0.105656865, 0.0, 0.0, 0.0),
    float4(0.387556201, 0.130243864, 0.12916295, 0.127558207), float4(0.119821912, 0.105656865, 0.0, 0.0),
    float4(0.25594853, 0.13160767, 0.130243864, 0.12916295), float4(0.127558207, 0.119821912, 0.105656865, 0.0),
    float4(0.181699668, 0.174543057, 0.165428103, 0.153423683), float4(0.136897049, 0.112699826, 0.073877908, 0.00143070645),
    float4(0.181699668, 0.174543057, 0.165428103, 0.153423683), float4(0.136897049, 0.112699826, 0.073877908, 0.00143070645),
    float4(0.181699668, 0.174543057, 0.165428103, 0.153423683), float4(0.136897049, 0.112699826, 0.073877908, 0.00143070645),
    float4(0.181699668, 0.174543057, 0.165428103, 0.153423683), float4(0.136897049, 0.112699826, 0.073877908, 0.00143070645),
    float4(0.344902056, 0.276893624, 0.204651741, 0.127769051), float4(0.0457835288, 0.0, 0.0, 0.0),
};
// By thread of a probe (row * 4 + column of its block of four): its directions in the probe's frame.
static const float4 LOCAL_X[16] = {
    float4(-0.947772528, -0.792882154, -0.947772528, -0.972146264), float4(-0.754075739, -0.641455137, -0.760054555, -0.875873519), float4(-0.466044437, -0.24501406, -0.421798456, -0.606123282), float4(4.85500296e-17, 0.216322895, 5.95267905e-17, -0.216322895),
    float4(-0.760054555, -0.641455137, -0.754075739, -0.875873519), float4(-0.442838523, -0.176084807, -0.442838523, -0.51134588), float4(1.07820848e-17, 0.25567294, 3.13109048e-17, -0.25567294), float4(0.466044437, 0.606123282, 0.421798456, 0.24501406),
    float4(-0.421798456, -0.24501406, -0.466044437, -0.606123282), float4(3.13109048e-17, 0.25567294, 1.07820848e-17, -0.25567294), float4(0.442838523, 0.51134588, 0.442838523, 0.176084807), float4(0.754075739, 0.875873519, 0.760054555, 0.641455137),
    float4(5.95267905e-17, 0.216322895, 4.85500296e-17, -0.216322895), float4(0.421798456, 0.606123282, 0.466044437, 0.24501406), float4(0.760054555, 0.875873519, 0.754075739, 0.641455137), float4(0.947772528, 0.972146264, 0.947772528, 0.792882154),
};
static const float4 LOCAL_Y[16] = {
    float4(-0.216322895, 0, 0.216322895, 0), float4(0.24501406, 0.466044437, 0.606123282, 0.421798456), float4(0.641455137, 0.754075739, 0.875873519, 0.760054555), float4(0.792882154, 0.947772528, 0.972146264, 0.947772528),
    float4(-0.606123282, -0.466044437, -0.24501406, -0.421798456), float4(-0.25567294, 0, 0.25567294, 0), float4(0.176084807, 0.442838523, 0.51134588, 0.442838523), float4(0.641455137, 0.760054555, 0.875873519, 0.754075739),
    float4(-0.875873519, -0.754075739, -0.641455137, -0.760054555), float4(-0.51134588, -0.442838523, -0.176084807, -0.442838523), float4(-0.25567294, 0, 0.25567294, 0), float4(0.24501406, 0.421798456, 0.606123282, 0.466044437),
    float4(-0.972146264, -0.947772528, -0.792882154, -0.947772528), float4(-0.875873519, -0.760054555, -0.641455137, -0.754075739), float4(-0.606123282, -0.421798456, -0.24501406, -0.466044437), float4(-0.216322895, 0, 0.216322895, 0),
};
static const float4 LOCAL_Z[16] = {
    float4(0.234375, 0.609375, 0.234375, 0.234375), float4(0.609375, 0.609375, 0.234375, 0.234375), float4(0.609375, 0.609375, 0.234375, 0.234375), float4(0.609375, 0.234375, 0.234375, 0.234375),
    float4(0.234375, 0.609375, 0.609375, 0.234375), float4(0.859375, 0.984375, 0.859375, 0.859375), float4(0.984375, 0.859375, 0.859375, 0.859375), float4(0.609375, 0.234375, 0.234375, 0.609375),
    float4(0.234375, 0.609375, 0.609375, 0.234375), float4(0.859375, 0.859375, 0.984375, 0.859375), float4(0.859375, 0.859375, 0.859375, 0.984375), float4(0.609375, 0.234375, 0.234375, 0.609375),
    float4(0.234375, 0.234375, 0.609375, 0.234375), float4(0.234375, 0.234375, 0.609375, 0.609375), float4(0.234375, 0.234375, 0.609375, 0.609375), float4(0.234375, 0.234375, 0.234375, 0.609375),
};
// By dword written: the constants of its two harmonics, times the solid angle of a direction.
static const float2 HARMONIC[14] = {
    float2(0.0276946109, 0.0276946109), float2(0.0276946109, 0.0479684883), float2(0.0479684883, 0.0479684883), float2(0.0479684883, 0.0479684883),
    float2(0.0479684883, 0.0479684883), float2(0.0479684883, 0.0479684883), float2(0.107260653, 0.107260653), float2(0.107260653, 0.0536303266),
    float2(0.107260653, 0.107260653), float2(0.107260653, 0.0536303266), float2(0.107260653, 0.107260653), float2(0.107260653, 0.0536303266),
    float2(0.0928906134, 0.0928906134), float2(0.0928906134, 0),
};

groupshared float4 toned[2 * 64];
groupshared float2 sums[32 * 14];

void write_level(uint packed_view, uint plain_view, uint2 at, float3 c) {
    if (frame[2].w != 0) {
        RWTexture2D<float4> to = ResourceDescriptorHeap[view_of(packed_view)];
        to[at] = asfloat(shared_exponent(c));
    } else {
        RWTexture2D<float4> to = ResourceDescriptorHeap[view_of(plain_view)];
        to[at] = float4(c, 0.0);
    }
}

float3 level_texel(uint row, uint first) {
    float4 sum = 0.0;
    for (uint j = 0; j < 8; ++j) {
        const uint of = SAMPLE_OF[row][j >> 2] >> ((j & 3) * 8) & 63u;
        sum += SAMPLE_WEIGHT[row * 2 + (j >> 2)][j & 3] * toned[first + of];
    }
    return sum.w > 0.0 ? sum.rgb * (1.0 / sum.w) : 0.0;
}

[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID, uint t : SV_GroupIndex) {
    const uint pair = (group.x + ud[1].z) << 1;
    const uint side = (t >> 2) & 1, x = t & 3, y = t >> 3, me = y << 2 | x;
    ByteAddressBuffer view = ResourceDescriptorHeap[slot_of(ud[1].w)];
    const uint view_start = start_of(ud[1].w);
    const uint2 grid = view.Load2(view_start + 1796);
    const float2 texel = asfloat(view.Load2(view_start + 1812));
    const uint probes = grid.x * grid.y * frame[31].y;

    // Both records of the group: (place), distance, normal. A probe not in use has a negative one.
    ByteAddressBuffer records = ResourceDescriptorHeap[slot_of(ud[2].x)];
    const uint record = pair * 12 + start_of(ud[2].x);
    const uint4 both = records.Load4(record + 4);
    const bool first_on = pair < probes && asfloat(both.x) >= 0.0;
    const bool second_on = pair + 1 < probes && asfloat(both.w) >= 0.0;
    if (!first_on && !second_on) return;
    const bool on = side ? second_on : first_on;
    const uint packed_normal = side ? records.Load(record + 20) : both.y;
    const uint probe = pair + side;
    const uint2 at = uint2(probe & 255, probe >> 8);

    // The thread's four directions of the 64: (0, 1), (1, 1), (1, 0), (0, 0) as gathered.
    ByteAddressBuffer exposure = ResourceDescriptorHeap[slot_of(ud[2].z)];
    const float2 scale = asfloat(exposure.Load2(start_of(ud[2].z)));
    Texture2D<float4> radiance = ResourceDescriptorHeap[view_of(ud[2].y)];
    const float2 uv = texel * (1.0 + float2(at * 8 + uint2(x, y) * 2));
    const float4 r = scale.x * radiance.GatherRed(nearest, uv);
    const float4 g = scale.x * radiance.GatherGreen(nearest, uv);
    const float4 b = scale.x * radiance.GatherBlue(nearest, uv);
    Texture2D<float4> average = ResourceDescriptorHeap[view_of(ud[2].w)];
    const float tone = asfloat(frame[29].x) * average.Load(int3(0, 0, 0)).x;
    const float4 w = 1.0 / (1.0 + tone * (0.212500006 * r + 0.715399981 * g + 0.0720999986 * b));
    const uint mine = side * 64 + x * 16 + y * 2;
    toned[mine + 1] = w.x * float4(r.x, g.x, b.x, 1.0);
    toned[mine + 9] = w.y * float4(r.y, g.y, b.y, 1.0);
    toned[mine + 8] = w.z * float4(r.z, g.z, b.z, 1.0);
    toned[mine] = w.w * float4(r.w, g.w, b.w, 1.0);

    // Those directions in the world, by the probe's frame.
    const float3 n = normalize(-1.0 + 0.00784313772 * float3(packed_normal & 255, packed_normal >> 8 & 255, packed_normal >> 16 & 255));
    const float s = n.z >= 0.0 ? 1.0 : -1.0;
    const float a = 1.0 / (n.z + s);
    const float3 u = float3(s * a * n.x * n.x - 1.0, s * a * n.x * n.y, s * n.x);
    const float3 v = float3(a * n.x * n.y, a * n.y * n.y - s, n.y);
    const float4 lx = LOCAL_X[me], ly = LOCAL_Y[me], lz = LOCAL_Z[me];
    const float4 dx = lx * u.x + ly * v.x + lz * n.x;
    const float4 dy = lx * u.y + ly * v.y + lz * n.y;
    const float4 dz = lx * u.z + ly * v.z + lz * n.z;
    const float4 xz = dx * dz, yz = dy * dz, xy = dx * dy, zz = dz * dz - 0.333333333, xx = dx * dx - dy * dy;
    const uint to = t * 14;
    sums[to] = float2(dot(r, 1.0), dot(g, 1.0));
    sums[to + 1] = float2(dot(b, 1.0), dot(r, dx));
    sums[to + 2] = float2(dot(r, dy), dot(g, dy));
    sums[to + 3] = float2(dot(b, dy), dot(g, dx));
    sums[to + 4] = float2(dot(r, dz), dot(g, dz));
    sums[to + 5] = float2(dot(b, dz), dot(b, dx));
    sums[to + 6] = float2(dot(r, xz), dot(g, xz));
    sums[to + 7] = float2(dot(b, xz), dot(r, xx));
    sums[to + 8] = float2(dot(r, yz), dot(g, yz));
    sums[to + 9] = float2(dot(b, yz), dot(g, xx));
    sums[to + 10] = float2(dot(r, xy), dot(g, xy));
    sums[to + 11] = float2(dot(b, xy), dot(b, xx));
    sums[to + 12] = float2(dot(r, zz), dot(g, zz));
    sums[to + 13] = float2(dot(b, zz), 0.0);
    GroupMemoryBarrierWithGroupSync();

    if (!on) return;
    write_level(ud[3].x, ud[3].y, at * 4 + uint2(x, y), scale.y * level_texel(me, side * 64));
    if (me < 5) {
        const float3 c = scale.y * level_texel(16 + me, side * 64);
        if (me < 4) write_level(ud[3].z, ud[3].w, at * 2 + uint2(me & 1, me >> 1), c);
        else write_level(ud[4].x, ud[4].y, at, c);
    }
    if (me < 14) {
        // One dword a thread: two of the sums, over the probe's sixteen threads.
        float2 sum = 0.0;
        for (uint j = 0; j < 16; ++j) sum += sums[((j & 3) | side << 2 | (j & 12) << 1) * 14 + me];
        sum = clamp(sum * (scale.y * HARMONIC[me]), -65504.0, 65504.0);
        RWByteAddressBuffer harmonics = ResourceDescriptorHeap[slot_of(ud[4].z)];
        harmonics.Store(probe * 56 + start_of(ud[4].z) + me * 4, f32tof16(sum.x) | f32tof16(sum.y) << 16);
    }
}
