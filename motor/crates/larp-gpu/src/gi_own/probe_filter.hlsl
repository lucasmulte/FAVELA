// FAVELA (s28-gipreco, see `gi_own.rs`): the radiance filter of the screen probes. A probe holds 64 directions of the half
// sphere over its surface; each one is averaged with the same direction of the probes around it (5x5 cells, 3x3 for the
// extra probes of a cell) and with the last frame's. What a neighbour takes (its record, its frame, where it lies, how
// much it counts) is worked out once a group, one neighbour a thread, and shared; the program this stands for works it
// out again in each of the 64 threads.

#define WORDS 7
#include "words.hlsl"

cbuffer FrameData : register(b128, space1) { uint4 frame[4096]; };
SamplerState tile_sampler : register(s0, space0);

static const float3 LUMA = float3(0.212500006, 0.715399981, 0.0720999986);

// The 25 cells around, then the extra layers of the middle one.
groupshared float4 near_normal[32];  // normal, 1 / (its z + its sign)
groupshared float4 near_offset[32];  // from this probe to it in the world, its tile's column
groupshared float4 near_weight[32];  // by depth; by depth and distance with a history, without one; its tile's row
groupshared float4 near_average[32]; // its average radiance, toned; cosine between the two normals
// The four cells of the last frame, by layer.
groupshared float4 past_normal[32];
groupshared float4 past_offset[32];
groupshared float4 past_weight[32];  // of a direction; by depth; by depth and normal; the same by its count of frames
groupshared float4 past_average[32]; // its average radiance and one, weighed
groupshared float2 past_extra[32];   // its note by depth, its tile's row
groupshared uint near_mask, near_self, past_mask, changed;
groupshared float3 tile[64];
groupshared float4 part_average[8];
groupshared float3 part_square[8];

// 1 / (z + its sign), for the frame of a normal.
float frame_of(float3 n) { return 1.0 / (n.z + (n.z >= 0.0 ? 1.0 : -1.0)); }

// A direction of the world in the frame of the normal `f.xyz`.
float3 into_frame(float3 d, float4 f)
{
    const float s = f.z >= 0.0 ? 1.0 : -1.0;
    const float m = f.x * d.x + f.y * d.y;
    const float g = f.w * m + d.z;
    return float3(s * f.x * g - d.x, f.y * g - s * d.y, f.z * d.z + m);
}

// Where a direction of the half sphere falls in a tile of 8 x 8. The ones under the surface give any point of it.
float2 tile_point(float3 l)
{
    const float2 a = abs(l.xy);
    const float t = min(a.x, a.y) * (1.0 / (5.42101086e-20 + max(a.x, a.y)));
    const float c = ((((t * -0.0251390971 + 0.0419038832) * t + 0.08817707) * t - 0.247333735) * t + 0.00615720171) * t + 0.636226535;
    const float turn = a.x < a.y ? 0.999995947 - c * t : c * t + 4.06758545e-06;
    const float r = sqrt(saturate(1.0 - l.z));
    const float y = turn * r, x = r - y;
    const float2 p = asfloat(asuint(float2(x, y)) ^ (asuint(l.xy) & 0x80000000u));
    return float2(p.x + p.y, p.x - p.y) * 4.0 + 4.0;
}

float3 soft(float3 c) { return select(c > 1.0, sqrt(c), c); }
float soft1(float c) { return c > 1.0 ? sqrt(c) : c; }

[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 id : SV_GroupThreadID, uint t : SV_GroupIndex)
{
    const uint probe = group.x + ud[1].z;
    ByteAddressBuffer records = ResourceDescriptorHeap[slot_of(ud[1].w)];
    const uint records_at = start_of(ud[1].w);
    const uint3 mine = records.Load3(records_at + probe * 12);
    const float depth = asfloat(mine.y);
    if (depth < 0.0) return;

    ByteAddressBuffer view = ResourceDescriptorHeap[slot_of(ud[2].y)];
    const uint view_at = start_of(ud[2].y);
    const uint3 grid = view.Load3(view_at + 1796);
    const float2 texel = asfloat(view.Load2(view_at + 1812));
    const uint layers = min(frame[31].y, 8u);
    ByteAddressBuffer camera = ResourceDescriptorHeap[slot_of(ud[2].x)];
    const uint camera_at = start_of(ud[2].x);
    const float4 lens_a = asfloat(camera.Load4(camera_at + 16));
    const float2 lens_b = asfloat(camera.Load2(camera_at + 32));
    const float3 lens_c = asfloat(camera.Load3(camera_at + 40));
    const float2 size = asfloat(camera.Load2(camera_at + 76));
    const float3x3 lens = float3x3(lens_a.xyz, float3(lens_a.w, lens_b), lens_c);

    const uint2 place = uint2(mine.x & 8191, mine.x >> 13 & 8191);
    const float2 at = 0.5 + float2(place);
    const float3 normal = unpack_normal(mine.z);
    const float3 here = depth * mul(lens, float3(at * size * float2(2.0, -2.0) + float2(-1.0, 1.0), 1.0));
    const float by_depth = 4.0 / max(9.99999975e-06, depth);

    ByteAddressBuffer exposure = ResourceDescriptorHeap[slot_of(ud[5].x)];
    const float2 expose = asfloat(exposure.Load2(start_of(ud[5].x)));
    Texture2D<float4> luminance = ResourceDescriptorHeap[view_of(ud[3].x)];
    const float average_luminance = luminance.Load(int3(0, 0, 0)).x;
    const float tone = asfloat(frame[5].y) * average_luminance;

    Texture2D<float4> radiance = ResourceDescriptorHeap[view_of(ud[5].y)];
    Texture2D<float4> distances = ResourceDescriptorHeap[view_of(ud[2].w)];
    const uint2 own = uint2(probe & 255, probe >> 8) * 8 + id.xy;
    const float3 now = radiance.Load(int3(own, 0)).xyz;
    const float hit = distances.Load(int3(own, 0)).x;
    tile[t] = now;
    if (t == 0) { near_mask = 0; near_self = 0; past_mask = 0; changed = 0; }
    GroupMemoryBarrierWithGroupSync();

    // One neighbour a thread: the first 32 in this frame, the others in the last one.
    if (t < 32) {
        const int2 away = t < 25 ? int2(t / 5, t % 5) - 2 : int2(0, 0);
        const uint layer = t < 25 ? 0 : t - 24;
        const int reach = probe >= grid.x * grid.y ? 1 : 2;
        const int2 cell = int2(place / grid.z) + away;
        bool on = all(abs(away) <= reach) && all(cell >= 0) && all(cell < int2(grid.xy)) && layer < layers;
        uint3 r = 0;
        uint other = 0;
        for (uint l = 0; on && l <= layer; ++l) {
            other = cell.x + grid.x * (cell.y + grid.y * l);
            r = records.Load3(records_at + other * 12);
            on = asfloat(r.y) >= 0.0 && (l == layer || (int)mine.x < 0);
        }
        const float far = asfloat(r.y);
        const float w = saturate(1.0 - abs(far - depth) * by_depth);
        if (on && w > 0.0) {
            const float3 n = unpack_normal(r.z);
            const float2 there = 0.5 + float2(r.x & 8191, r.x >> 13 & 8191);
            const float2 apart = float2(grid.xy) * size * (there - at);
            const float square = dot(apart, apart);
            near_normal[t] = float4(n, frame_of(n));
            near_offset[t] = float4(far * mul(lens, float3(there * size * float2(2.0, -2.0) + float2(-1.0, 1.0), 1.0)) - here, float((other & 255) * 8));
            near_weight[t] = float4(w, w / (1.0 + 0.25 * square), w / (1.0 + 0.00390625 * square), float((other >> 8) * 8));
            float4 c = 0.0;
            if (layer == 0 && (r.x & mine.x & 0x04000000u) != 0) {
                Buffer<float4> averages = ResourceDescriptorHeap[view_of(ud[5].z)];
                c.xyz = expose.x * unpack_radiance(asuint(averages.Load(other).x));
                c = float4(c.xyz / (1.0 + tone * dot(c.xyz, LUMA)), saturate(dot(normal, n)));
            }
            near_average[t] = c;
            InterlockedOr(near_mask, 1u << t);
            if (other == probe) near_self = 1u << t;
        }
    } else {
        const uint k = t - 32, layer = k >> 2;
        Texture2D<float4> motion = ResourceDescriptorHeap[view_of(ud[2].z)];
        const float2 from = size * (motion.Load(int3(place, 0)).xy + at);
        const int2 cell = int2(float2(grid.xy) * from - 0.5) + int2(k & 1, k >> 1 & 1);
        ByteAddressBuffer before = ResourceDescriptorHeap[slot_of(ud[3].y)];
        const uint before_at = start_of(ud[3].y);
        bool on = all(cell >= 0) && all(cell < int2(grid.xy)) && layer < layers;
        uint3 r = 0;
        uint other = 0;
        for (uint l = 0; on && l <= layer; ++l) {
            other = cell.x + grid.x * (cell.y + grid.y * l);
            r = before.Load3(before_at + other * 12);
            on = asfloat(r.y) >= 0.0 && (l == layer || (int)r.x < 0);
        }
        const float moved = asfloat(r.y) + asfloat(frame[16].w);
        const float w = saturate(1.0 - min(abs(asfloat(r.y) - depth), abs(moved - depth)) * by_depth);
        if (on && w > 0.0) {
            const float3 n = unpack_normal(r.z);
            const float2 there = 0.5 + float2(r.x & 8191, r.x >> 13 & 8191);
            const float2 apart = float2(grid.xy) * size * (there - at);
            const float near = w / (1.0 + 0.25 * dot(apart, apart));
            const float alike = max(0.0, dot(normal, n));
            const float3x3 last = float3x3(asfloat(frame[21].xyz), asfloat(frame[22].xyz), asfloat(frame[23].xyz));
            past_normal[k] = float4(n, frame_of(n));
            past_offset[k] = float4(moved * mul(last, float3(there * size * float2(2.0, -2.0) + float2(-1.0, 1.0), 1.0)) - here, float((other & 255) * 8));
            Buffer<float4> counts = ResourceDescriptorHeap[view_of(ud[4].x)];
            Buffer<float4> notes = ResourceDescriptorHeap[view_of(ud[3].z)];
            past_weight[k] = float4(near, w, alike * w, alike * w * float(asuint(counts.Load(other).x)));
            past_extra[k] = float2(w * float(asuint(notes.Load(other).x)), float((other >> 8) * 8));
            float4 c = 0.0;
            if (layer == 0 && (r.x & 0x04000000u) != 0) {
                Buffer<float4> averages = ResourceDescriptorHeap[view_of(ud[3].w)];
                c = near * alike * float4(unpack_radiance(asuint(averages.Load(other).x)), 1.0);
            }
            past_average[k] = c;
            InterlockedOr(past_mask, 1u << k);
        }
    }

    // The directions around in the tile, for the range a history may keep. The first of the tile stays out.
    float count = 1.0;
    float3 sum = now, square = now * now;
    [unroll] for (int j = 0; j < 9; ++j) {
        const uint2 c = id.xy + uint2(int2(j % 3, j / 3) - 1);
        const float w = all(c < 8) && any(c != 0) ? 1.0 : 0.0;
        const float3 v = w * tile[(c.y & 7) * 8 + (c.x & 7)];
        count += w; sum += v; square += v * v;
    }

    // This thread's direction in the world.
    const float2 uv = 0.25 * (0.5 + float2(id.xy)) - 1.0;
    const float2 pq = float2(uv.x + uv.y, uv.x - uv.y) * 0.5;
    const float r = max(abs(uv.x), abs(uv.y));
    const float phi = 0.785398185 * ((abs(pq.y) - abs(pq.x)) / r + 1.0);
    const float sine = r * sqrt(2.0 - r * r);
    const float3 local = float3((pq.x < 0.0 ? -1.0 : 1.0) * cos(phi) * sine, (pq.y < 0.0 ? -1.0 : 1.0) * sin(phi) * sine, 1.0 - r * r);
    const float turn = normal.z >= 0.0 ? 1.0 : -1.0;
    const float lean = turn * normal.x * local.x + normal.y * local.y;
    const float lift = lean * frame_of(normal) + local.z;
    const float3 d = float3(normal.x * lift - local.x, normal.y * lift - turn * local.y, lean + normal.z * local.z);
    GroupMemoryBarrierWithGroupSync();

    // The last frame.
    float4 history = 0.0, past_sum = 0.0, past = 0.0;
    float past_note = 0.0;
    {
        Texture2D<float4> past_distances = ResourceDescriptorHeap[view_of(ud[4].y)];
        Texture2D<float4> past_radiance = ResourceDescriptorHeap[view_of(ud[4].z)];
        const float limit = asfloat(frame[7].x), slope = abs(1.0 / (1.0 - limit));
        for (uint m = past_mask; m != 0; m &= m - 1) {
            const uint i = firstbitlow(m);
            const float4 f = past_normal[i], o = past_offset[i], w = past_weight[i];
            const float2 extra = past_extra[i];
            const float3 l = into_frame(d, f);
            const int3 from = int3(int2(o.w, extra.y) + int2(min(tile_point(l), 7.0)), 0);
            const float3 v = min(hit, past_distances.Load(from).x) * d + o.xyz;
            const float cosine = dot(v, d) * rsqrt(dot(v, v));
            const float k = l.z > 0.0 ? w.x * saturate(slope * (cosine - limit)) : 0.0;
            history += k * float4(past_radiance.Load(from).xyz, 1.0);
            past_sum += w;
            past += past_average[i];
            past_note += extra.x;
        }
    }
    const uint frames = past_sum.z > 0.0 ? uint(past_sum.w / past_sum.z + 0.5) : 0;
    const bool known = frames != 0;
    ByteAddressBuffer ratio_view = ResourceDescriptorHeap[slot_of(ud[4].w)];
    const float ratio = asfloat(ratio_view.Load(start_of(ud[4].w)));

    // The neighbours, before the exposure.
    const float toned = tone * expose.x;
    const float first = 1.0 / (1.0 + toned * dot(now, LUMA));
    float4 total = first * float4(now, 1.0);
    for (uint m = near_mask & ~near_self; m != 0; m &= m - 1) {
        const uint i = firstbitlow(m);
        const float4 f = near_normal[i], o = near_offset[i], w = near_weight[i];
        const float3 l = into_frame(d, f);
        const float2 p = tile_point(l), corner = float2(o.w, w.w);
        const float3 c = radiance.SampleLevel(tile_sampler, texel * (corner + clamp(p, 0.5, 7.5)), 0.0).xyz;
        const float3 v = min(hit, distances.Load(int3(int2(corner) + int2(min(p, 7.0)), 0)).x) * d + o.xyz;
        const float cosine = dot(v, d) * rsqrt(dot(v, v));
        const float over = l.z > 0.0 ? 1.0 : 0.0;
        const float k = over * w.x;
        count += k; sum += k * c; square += k * c * c;
        const float a = over * (known ? w.y : w.z) * saturate(19.9999962 * (cosine - 0.949999988));
        total += a / (1.0 + toned * dot(c, LUMA)) * float4(c, 1.0);
    }

    // Half of the averages of the neighbours, four a thread.
    if (t < 8) {
        float4 s = 0.0;
        float3 q = 0.0;
        [unroll] for (uint j = 0; j < 4; ++j) {
            const uint i = t * 4 + j;
            if (near_mask >> i & 1) {
                const float4 c = near_average[i], w = near_weight[i];
                const float k = (known ? w.y : w.z) * c.w;
                s += k * float4(c.xyz, 1.0);
                q += k * c.xyz * c.xyz;
            }
        }
        part_average[t] = s;
        part_square[t] = q;
    }

    float3 result = expose.x * total.xyz;
    if (total.w > 0.0) result /= total.w;
    uint age = 1;
    float blend = 0.0;
    if (frame[2].x != 0) {
        age = min(frame[28].z, frames + 1);
        blend = min(asfloat(frame[3].z), 1.0 - 1.0 / float((int)age));
        if (history.w > 0.0) {
            float3 kept = history.xyz * (ratio / history.w);
            const float3 mean = sum / count;
            const float3 range = expose.x * sqrt(abs(square / count - mean * mean));
            const float3 middle = expose.x * mean;
            const float seen = asfloat(frame[33].x) * average_luminance + asfloat(frame[33].y);
            const float step = abs(soft1(seen * dot(kept, LUMA)) - soft1(seen * dot(middle, LUMA)));
            if (step - asfloat(frame[33].z) * soft1(max(0.00999999978, seen * dot(range, LUMA))) > 0.0) {
                kept = clamp(kept, middle - range, middle + range);
                InterlockedAdd(changed, 1);
            }
            result = lerp(soft(result), soft(kept), blend);
            result = select(result > 1.0, result * result, result);
        }
    }
    result *= expose.y;
    if (frame[2].w != 0) {
        RWTexture2D<float4> to = ResourceDescriptorHeap[view_of(ud[5].w)];
        to[own] = asfloat(shared_exponent(result));
    } else {
        RWTexture2D<float4> to = ResourceDescriptorHeap[view_of(ud[6].x)];
        to[own] = float4(result, 0.0);
    }
    GroupMemoryBarrierWithGroupSync();
    if (t != 0) return;

    // The probe's own record: how much of it changed, its average, for how many frames it has been kept.
    float4 s = 0.0;
    float3 q = 0.0;
    [unroll] for (uint n = 0; n < 8; ++n) { s += part_average[n]; q += part_square[n]; }
    const float moved = changed == 0 ? 0.0 : pow(saturate(1.11111116 * (saturate(asfloat(frame[29].y) * float(changed) / 64.0) - 0.100000001)), 0.150000006);
    RWBuffer<float4> notes = ResourceDescriptorHeap[view_of(ud[6].y)];
    const float4 note = notes[probe];
    const uint kind = mine.z >> 24;
    float drift = 0.0;
    if ((kind & 7) != 2 && (kind & 3) != 1 && past_sum.y > 0.0)
        drift = saturate(asfloat(frame[30].y) * 0.00392156886 * abs(float(asuint(note.x)) - past_note / past_sum.y));
    float3 average = s.w > 0.0 ? s.xyz / s.w : s.xyz;
    if (past.w > 0.0) {
        const float3 last = past.xyz * (ratio / past.w), mean = s.xyz / count;
        const float3 range = sqrt(abs((s.w > 0.0 ? q / s.w : 0.0) - mean * mean));
        const float power = asfloat(frame[8].x), left = blend * (power == 0.0 ? 1.0 : pow(1.0 - moved, power));
        average = lerp(average, clamp(last / (1.0 + tone * dot(last, LUMA)), mean - range, mean + range), left);
        average /= 1.0 - tone * dot(average, LUMA);
    }
    RWBuffer<float4> averages = ResourceDescriptorHeap[view_of(ud[6].z)];
    RWBuffer<float4> ages = ResourceDescriptorHeap[view_of(ud[6].w)];
    averages[probe] = float4(asfloat(shared_exponent(expose.y * average)), 0.0, 0.0, 0.0);
    notes[probe] = float4(note.x, asfloat(uint(15.0 * drift) << 4 | uint(15.0 * moved)), note.zw);
    ages[probe] = asfloat(max(1, int((1.0 - max(moved, drift)) * float((int)age))));
}
