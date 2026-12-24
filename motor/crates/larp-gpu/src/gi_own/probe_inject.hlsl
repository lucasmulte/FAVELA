// FAVELA (s28-gipreco, see `gi_own.rs`): gathers the rays of a screen probe into its 64 directions of the half sphere over
// its surface. A direction takes the rays within ten degrees of it, or else the nearest one. Which ones those are is
// found first, by the angle alone, and only their light is read. The irradiance cache around the probe, for the ground
// under its rays, is looked up once a group, one of its eight corners a thread, and what a ray hit only for the 32 rays
// that ask; the program this stands for looks both up again for every ray.
//
// The rays in use have to be the first of the probe's 128 (and the last eight, for the other side), as both programs
// that write the list leave them: past a gap, the title's own program reads group memory that nothing wrote.

#define WORDS 10
#include "words.hlsl"

cbuffer SunData : register(b128, space1) { uint4 sun[4096]; };
cbuffer GroundData : register(b129, space1) { uint4 ground[4096]; };
cbuffer ViewData : register(b130, space1) { uint4 view[4096]; };
cbuffer FrameData : register(b131, space1) { uint4 frame[4096]; };
SamplerState gather_sampler : register(s0, space0);
SamplerState map_sampler : register(s1, space0);
SamplerComparisonState shadow_sampler : register(s2, space0);

static const float NONE = -1000.0;

groupshared float3 way[128];   // where each ray goes, in the world
groupshared float4 light[128]; // what it brings and from how far
groupshared float2 corner[8];  // of the cells of the cache around the probe: how much it counts, the level of its ground
groupshared uint rays, wanted, faint, over, wet_sum, lit_sum;

// The direction of a point of the square, -1 to 1: the whole sphere, with equal areas.
float3 unfold(float2 p)
{
    const float2 a = abs(p);
    const float h = 1.0 - a.x - a.y, r = 1.0 - abs(h);
    const float turn = r != 0.0 ? 0.785398185 * ((a.y - a.x) / r + 1.0) : 0.0;
    const float s = r * sqrt(2.0 - r * r);
    return float3((p.x < 0.0 ? -s : s) * cos(turn), (p.y < 0.0 ? -s : s) * sin(turn), h < 0.0 ? r * r - 1.0 : 1.0 - r * r);
}

// The square's point of a direction, 0 to 1.
float2 fold(float3 n)
{
    const float2 a = abs(n.xy);
    const float t = min(a.x, a.y) * (1.0 / (5.42101086e-20 + max(a.x, a.y)));
    const float c = ((((t * -0.0251390971 + 0.0419038832) * t + 0.08817707) * t - 0.247333735) * t + 0.00615720171) * t + 0.636226535;
    const float r = sqrt(1.0 - abs(n.z));
    const float y = r * (a.x < a.y ? 0.999995947 - c * t : 4.06758545e-06 + c * t), x = r - y;
    const float2 p = n.z < 0.0 ? 1.0 - float2(y, x) : float2(x, y);
    return 0.5 + 0.5 * asfloat(asuint(p) ^ (asuint(n.xy) & 0x80000000u));
}

// One of the eight cells of the irradiance cache around the probe.
float2 cache_corner(float3 here, float3 normal, uint i)
{
    ByteAddressBuffer cache = ResourceDescriptorHeap[slot_of(ud[6].z)];
    const uint at = start_of(ud[6].z), count = cache.Load(at + 1836);
    float3 p;
    uint c = 0;
    [loop] for (;; ++c) {
        const float4 v = asfloat(cache.Load4(at + 1200 + 16 * c));
        p = v.xyz + float3(v.ww, asfloat(cache.Load(at + 1292 + 16 * c))) * here;
        if (all(abs(p) <= 1.0) || count - 1 <= c || c >= 4095) break;
    }
    if (count - 1 == c && max(max(abs(p.x), abs(p.y)), abs(p.z)) >= 1.0) return float2(0.0, NONE);
    const uint2 dims = cache.Load2(at + 1032);
    const float3 across = float3(dims.xxy);
    const int3 cell = int3(floor((0.5 + 0.5 * p) * across - 0.5)) + int3(i >> 2, i >> 1 & 1, i & 1);
    const int2 limit = int2(cache.Load2(at + 1420));
    if (any(cell < 0) || any(cell >= limit.xxy)) return float2(0.0, NONE);
    Buffer<float4> cells = ResourceDescriptorHeap[view_of(ud[6].w)];
    const uint entry = asuint(cells.Load(dims.y * cell.y + cell.z + dims.y * cell.x * dims.x + dims.x * c * dims.x * dims.y).x);
    const uint kind = (int)entry < 0 ? 8189 : entry >> 17 & 4095;
    if ((entry & 0x20000000u) != 0 || (kind != 8189 && kind != 0)) return float2(0.0, NONE);

    const float4 middle = asfloat(cache.Load4(at + 1040 + 16 * c));
    const float3 to = middle.xyz + float3(middle.ww, asfloat(cache.Load(at + 1132 + 16 * c))) * (2.0 * ((0.5 + float3(cell)) / across) - 1.0) - here;
    const float square = dot(to, to), far = sqrt(square);
    const uint size = cache.Load(at + 1416);
    const float2 q = float(size) * fold(-to / far);
    Texture2D<float4> depths = ResourceDescriptorHeap[view_of(ud[4].x)];
    const float2 corner_at = float2((size + 2) * uint2(entry & 127, entry >> 7 & 1023) + 1);
    const float4 seen = select(far <= max(0.0, depths.Gather(gather_sampler, asfloat(cache.Load2(at + 1360)) * (corner_at + q))), 1.0, 0.0);
    const float2 f = min(frac(q - 0.5), 0.99999994);
    const float shown = lerp(lerp(seen.w, seen.z, f.x), lerp(seen.x, seen.y, f.x), f.y);
    float w = max(0.0, dot(normal, to * rsqrt(square))) * max(0.0, shown);
    if (w < 0.200000003) w *= 24.9999981 * (w * w);
    if (!(w > 0.0)) return float2(0.0, NONE);
    Buffer<uint4> levels = ResourceDescriptorHeap[view_of(ud[4].z)];
    return float2(w, f16tof32(levels.Load(entry & 131071).x & 65535));
}

// How much of a small light a ray that hit one takes from it.
float small_light(uint3 hit, float3 to, float far)
{
    const uint at = (hit.y >> 17) * 64 + 52;
    uint first;
    if ((hit.z & 0x20000000u) == 0) {
        ByteAddressBuffer things = ResourceDescriptorHeap[slot_of(ud[3].x)];
        first = things.Load(start_of(ud[3].x) + at);
    } else {
        ByteAddressBuffer things = ResourceDescriptorHeap[slot_of(ud[4].w)];
        first = things.Load(start_of(ud[4].w) + at);
    }
    ByteAddressBuffer materials = ResourceDescriptorHeap[slot_of(ud[5].x)];
    const uint material = start_of(ud[5].x) + (16383 & first + (hit.y & 1023)) * 116;
    const uint kind = materials.Load(material);
    const bool wide = (kind & 7) == 2;
    if (!wide && (kind & 3) != 1) return 0.0;
    const uint c = materials.Load(material + 88);
    const float power = length(exp2(float((int)(c >> 27) - 24)) * float3(c & 510, c >> 9 & 510, c >> 18 & 510));
    ByteAddressBuffer camera = ResourceDescriptorHeap[slot_of(ud[2].z)];
    const float2 scale = asfloat(camera.Load2(start_of(ud[2].z) + 72));
    const float k = wide ? 2.0 : 1.0;
    return saturate(16.0 * scale.x * scale.y * asfloat(view[5].y) * power * rsqrt(dot(to, to))) * saturate(-2.0 / k * (far - k));
}

// How much of the sun reaches a point.
float sunlight(float3 at)
{
    const float3 p = float3(dot(asfloat(sun[33].xyz), at), dot(asfloat(sun[34].xyz), at), dot(asfloat(sun[35].xyz), at)) + asfloat(uint3(sun[33].w, sun[34].w, sun[35].w));
    const float2 e = abs(p.xy * 2.0 - 1.0);
    float3 v = 0.0;
    float edge = 1.0;
    if (all(e <= 1.0)) {
        Texture2D<float4> clouds = ResourceDescriptorHeap[view_of(ud[3].z)];
        v = clouds.SampleLevel(map_sampler, p.xy, 0.0).xyz;
        edge = saturate(10.0 * (max(e.x, e.y) - 0.899999976));
    }
    ByteAddressBuffer cache = ResourceDescriptorHeap[slot_of(ud[6].z)];
    const float2 floor_of = asfloat(cache.Load2(start_of(ud[6].z) + 580));
    const float through = saturate(exp2(-1.44269502 * min(v.z, max(0.0, v.y * p.z - v.x))) + floor_of.y);
    float left = lerp(through, floor_of.x, edge);
    if (!(left > 0.0)) return left;
    if (sun[3].w == 0) return 0.0;

    const float3 s = asfloat(sun[0].xyz) * at.x + asfloat(sun[1].xyz) * at.y + asfloat(sun[2].xyz) * at.z;
    const float reach = 0.5 - asfloat(sun[4].z);
    ByteAddressBuffer far_view = ResourceDescriptorHeap[slot_of(ud[3].y)];
    uint k = 3;
    float3 in_slice = asfloat(sun[12].xyz) * s + asfloat(sun[16].xyz);
    [unroll] for (int j = 2; j >= 0; --j) {
        const float3 q = asfloat(sun[9 + j].xyz) * s + asfloat(sun[13 + j].xyz);
        bool inside = reach > max(abs(q.x), abs(q.y));
        if (j == 0) inside = inside && far_view.Load(start_of(ud[3].y) + 1324) == 0x3F800000;
        if (inside) { k = j; in_slice = q; }
    }
    ByteAddressBuffer sky = ResourceDescriptorHeap[slot_of(ud[7].x)];
    const float low = saturate(asfloat(sky.Load(start_of(ud[7].x) + 280)) + 1.0) * (1.0 / asfloat(sun[21].x));
    const float near = asfloat(sun[17][k]);
    const float reference = in_slice.z - near - 0.5 * min(low * asfloat(sun[18][k]) + near, asfloat(sun[19][k]));
    Texture2D<float> shadows = ResourceDescriptorHeap[view_of(ud[4].y)];
    return left * shadows.SampleCmpLevelZero(shadow_sampler, float2(0.5 + in_slice.x, 0.25 * (0.5 + float(k) + in_slice.y)), reference);
}

[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 id : SV_GroupThreadID, uint t : SV_GroupIndex)
{
    const uint probe = group.x + ud[2].x;
    ByteAddressBuffer records = ResourceDescriptorHeap[slot_of(ud[2].y)];
    const uint3 mine = records.Load3(start_of(ud[2].y) + probe * 12);
    const float depth = asfloat(mine.y);
    if (depth < 0.0) return;

    ByteAddressBuffer camera = ResourceDescriptorHeap[slot_of(ud[2].z)];
    const uint camera_at = start_of(ud[2].z);
    const float4 lens_a = asfloat(camera.Load4(camera_at + 16)), lens_b = asfloat(camera.Load4(camera_at + 32));
    const float lens_c = asfloat(camera.Load(camera_at + 48));
    const float2 size = asfloat(camera.Load2(camera_at + 76));
    const float3 on_screen = float3((0.5 + float2(mine.x & 8191, mine.x >> 13 & 8191)) * size * float2(2.0, -2.0) + float2(-1.0, 1.0), 1.0);
    const float3 here = depth * float3(dot(lens_a.xyz, on_screen), dot(float3(lens_a.w, lens_b.xy), on_screen), dot(float3(lens_b.zw, lens_c), on_screen));
    const float3 normal = unpack_normal(mine.z);
    const bool special = (mine.x & 0x04000000u) != 0, sunk = (mine.x & 0x08000000u) != 0;
    if (t == 0) {
        Buffer<float4> marks = ResourceDescriptorHeap[view_of(ud[2].w)];
        faint = asuint(marks.Load(probe).x);
        rays = 0; wanted = 0; over = 0; wet_sum = 0; lit_sum = 0;
    }
    GroupMemoryBarrierWithGroupSync();

    // Two rays a thread.
    Buffer<float4> requests = ResourceDescriptorHeap[view_of(ud[6].x)];
    Buffer<float4> colors = ResourceDescriptorHeap[view_of(ud[5].z)];
    Buffer<float4> distances = ResourceDescriptorHeap[view_of(ud[5].w)];
    float3 first_way = 0.0;
    float first_far = 0.0, level = NONE;
    bool asks = false, by_cache = false;
    uint alive = 0;
    [unroll] for (uint i = 0; i < 2; ++i) {
        const uint slot = t + i * 64, ray = (probe << 7) + slot;
        const uint request = asuint(requests.Load(ray).x);
        float3 d = 0.0;
        float4 c = 0.0;
        if ((int)request >= 0) {
            ++alive;
            d = unfold(0.000244170427 * float2(request & 8191, request >> 13 & 8191) - 1.0);
            c = float4(unpack_radiance(asuint(colors.Load(ray).x)), distances.Load(ray).x);
            if (special && slot > 119) c.xyz *= saturate(10.0 * (c.w - 0.100000001));
        }
        way[slot] = d;
        light[slot] = float4(min(c.xyz, 65504.0), c.w);
        if (slot < 32 && (int)request >= 0) {
            Buffer<float4> hits = ResourceDescriptorHeap[view_of(ud[6].y)];
            const uint3 hit = asuint(float3(hits.Load(ray * 3).x, hits.Load(ray * 3 + 1).x, hits.Load(ray * 3 + 2).x));
            first_way = d;
            first_far = c.w;
            asks = true;
            if ((hit.y & 1023) != 1023 && (int)hit.z < 0) {
                const uint kind = mine.z >> 24;
                if ((kind & 7) != 2 && (kind & 3) != 1) {
                    const float w = small_light(hit, here + c.w * d, c.w);
                    if (w > 0.0) InterlockedAdd(faint, uint(255.0 * w));
                }
                if (hit.x >> 27 != 31) {
                    ByteAddressBuffer levels = ResourceDescriptorHeap[slot_of(ud[5].y)];
                    level = f16tof32(levels.Load(start_of(ud[5].y) + (hit.x >> 27) * 4) & 65535);
                }
            } else if (d.z < 0.0 && !sunk) {
                by_cache = true;
                InterlockedOr(wanted, 1);
            }
        }
    }
    if (alive != 0) InterlockedAdd(rays, alive);
    GroupMemoryBarrierWithGroupSync();

    if (t < 8 && wanted != 0) corner[t] = cache_corner(here, normal, t);
    GroupMemoryBarrierWithGroupSync();
    if (by_cache) {
        float best = 0.0;
        [unroll] for (uint n = 0; n < 8; ++n) {
            const float2 c = corner[n];
            if (c.x > best) { best = c.x; level = c.y; }
        }
    }

    // The rays that go through the level of the ground on their way: how deep, how wet, how lit.
    if (asks && (sunk || (level != NONE && first_way.z < 0.0))) {
        const float3 shift = asfloat(view[12].xyz);
        const float drop = max(0.0, here.z - (sunk ? here.z - shift.z : level) - shift.z);
        const float s = max(9.99999975e-05, drop / abs(first_way.z));
        if (s < first_far) {
            const float3 at = here + s * first_way;
            ByteAddressBuffer cache = ResourceDescriptorHeap[slot_of(ud[6].z)];
            const float3 light_way = asfloat(cache.Load3(start_of(ud[6].z) + 236));
            ByteAddressBuffer far_view = ResourceDescriptorHeap[slot_of(ud[3].y)];
            const float3 area = asfloat(far_view.Load3(start_of(ud[3].y) + 836));
            const float2 uv = (at.xy - area.xy - shift.xy) / (area.z - area.x);
            float wet = 0.0;
            if (all(uv == saturate(uv))) {
                Texture2D<float4> water = ResourceDescriptorHeap[view_of(ud[3].w)];
                wet = saturate(asfloat(ground[118].x) * water.SampleLevel(map_sampler, uv, 0.0).z);
            }
            const float g = asfloat(frame[29].w);
            const float q = 1.0 + g * g - 2.0 * g * dot(light_way, first_way * float3(1.0, 1.0, -1.0));
            const float phase = asfloat(0x5F3759DF - (asint(q * q * q) >> 1)) * (1.0 - g * g);
            const float lit = wet > 0.0 ? phase * wet * sunlight(at) : 0.0;
            InterlockedMax(over, uint(255.0 * max(0.0, asfloat(ground[172].w) - drop)));
            InterlockedAdd(wet_sum, uint(255.0 * wet));
            InterlockedAdd(lit_sum, uint(255.0 * lit));
        }
    }

    // This thread's direction in the world.
    const float2 uv = 0.25 * (0.5 + float2(id.xy)) - 1.0;
    const float2 pq = float2(uv.x + uv.y, uv.x - uv.y) * 0.5;
    const float r = max(abs(uv.x), abs(uv.y));
    const float phi = 0.785398185 * ((abs(pq.y) - abs(pq.x)) / r + 1.0);
    const float sine = r * sqrt(2.0 - r * r);
    const float3 local = float3((pq.x < 0.0 ? -sine : sine) * cos(phi), (pq.y < 0.0 ? -sine : sine) * sin(phi), 1.0 - r * r);
    const float turn = normal.z >= 0.0 ? 1.0 : -1.0;
    const float lean = turn * normal.x * local.x + normal.y * local.y;
    const float lift = lean / (normal.z + turn) + local.z;
    const float3 d = float3(normal.x * lift - local.x, normal.y * lift - turn * local.y, lean + normal.z * local.z);

    // (they fill the first slots: the ones past them point nowhere, and four at a time may look at those)
    const uint sent = rays, last = special ? max(sent, 8u) - 8 : sent;
    float4 total = 0.0;
    float weight = 0.0, best = 0.0;
    uint nearest = 0;
    [loop] for (uint from = 0; from < last; from += 32) {
        const uint until = min(last, from + 32);
        uint near = 0;
        [loop] for (uint i = from; i < until; i += 4) {
            const float4 c = float4(dot(d, way[i]), dot(d, way[i + 1]), dot(d, way[i + 2]), dot(d, way[i + 3]));
            [unroll] for (uint j = 0; j < 4; ++j) {
                if (c[j] > best) { best = c[j]; nearest = i + j; }
                near |= c[j] > 0.984375 ? 1u << (i + j & 31) : 0u;
            }
        }
        [loop] for (; near != 0; near &= near - 1) {
            const uint i = from + firstbitlow(near);
            const float w = saturate(64.0 * (dot(d, way[i]) - 0.984375));
            total += w * light[i];
            weight += w;
        }
    }
    if (weight > 0.0) total /= weight;
    else if (best > 0.0) total = light[nearest];

    const uint2 own = uint2(probe & 255, probe >> 8) * 8 + id.xy;
    if (frame[2].w != 0) {
        RWTexture2D<float4> to = ResourceDescriptorHeap[view_of(ud[7].w)];
        to[own] = asfloat(shared_exponent(total.xyz));
    } else {
        RWTexture2D<float4> to = ResourceDescriptorHeap[view_of(ud[8].x)];
        to[own] = float4(total.xyz, 0.0);
    }
    RWTexture2D<float4> how_far = ResourceDescriptorHeap[view_of(ud[8].y)];
    how_far[own] = float4(total.w, 0.0, 0.0, 0.0);
    GroupMemoryBarrierWithGroupSync();
    if (t != 0) return;

    // The probe's own record: the average of its eight rays to the other side, and the sums of the ground.
    float4 back = 0.0;
    if (special && sent != 0) {
        ByteAddressBuffer exposure = ResourceDescriptorHeap[slot_of(ud[7].y)];
        Texture2D<float4> luminance = ResourceDescriptorHeap[view_of(ud[7].z)];
        const float tone = 0.00999999978 * luminance.Load(int3(0, 0, 0)).x * asfloat(exposure.Load(start_of(ud[7].y)));
        [unroll] for (uint i = 120; i < 128; ++i) {
            const float3 c = light[i].xyz;
            back += float4(c, 1.0) / (1.0 + tone * dot(c, float3(0.212500006, 0.715399981, 0.0720999986)));
        }
        back.xyz /= back.w;
    }
    RWBuffer<float4> faints = ResourceDescriptorHeap[view_of(ud[8].z)];
    RWBuffer<float4> backs = ResourceDescriptorHeap[view_of(ud[8].w)];
    RWBuffer<float4> grounds = ResourceDescriptorHeap[view_of(ud[9].x)];
    faints[probe] = float4(asfloat(uint(0.03125 * float(faint))), 0.0, 0.0, 0.0);
    backs[probe] = asfloat(shared_exponent(back.xyz));
    const float shallow = over == 0 ? 1.0 : saturate(1.0 - 0.00392156886 * float(over) / asfloat(ground[172].w));
    grounds[probe] = asfloat(uint(31.0 * saturate(0.000122549027 * float(lit_sum))) << 6 | uint(63.0 * shallow) | uint(31.0 * saturate(0.000122549027 * float(wet_sum))) << 11);
}
