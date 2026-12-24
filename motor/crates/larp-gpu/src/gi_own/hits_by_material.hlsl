// FAVELA (s28-gipreco, see `gi_own.rs`): sorts the rays of the screen probes by the material they hit: adds to each
// material's count and writes every ray in its place. The equal ones of a wave go together, by its own votes; in the
// program this stands for each thread looks at all 32.

#define WORDS 3
#include "words.hlsl"

cbuffer FrameData : register(b128, space1) { uint4 frame[4096]; };

groupshared uint base[32];

[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID, uint t : SV_GroupIndex)
{
    const uint ray = ((group.x + ud[1].z) << 5) + t, probe = ray >> 7;
    ByteAddressBuffer view = ResourceDescriptorHeap[slot_of(ud[1].w)];
    const uint2 grid = view.Load2(start_of(ud[1].w) + 1796);
    uint material = 65535;
    if (probe < grid.x * grid.y * frame[31].y) {
        Buffer<float4> materials = ResourceDescriptorHeap[view_of(ud[2].x)];
        material = asuint(materials.Load(ray).x);
    }
    const bool on = material != 65535;
    uint count = 0, rank = 0, owner = 0;
    if (on) {
        [loop] for (;;) {
            if (WaveReadLaneFirst(material) == material) {
                count = WaveActiveCountBits(true);
                rank = WavePrefixCountBits(true);
                owner = WaveReadLaneFirst(t);
                break;
            }
        }
        if (rank == 0) {
            RWByteAddressBuffer counts = ResourceDescriptorHeap[slot_of(ud[2].y)];
            uint before;
            counts.InterlockedAdd(start_of(ud[2].y) + material * 4, count, before);
            base[t] = before;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (on) {
        Buffer<float4> firsts = ResourceDescriptorHeap[view_of(ud[2].z)];
        RWBuffer<float4> sorted = ResourceDescriptorHeap[view_of(ud[2].w)];
        sorted[base[owner] + rank + asuint(firsts.Load(material).x)] = asfloat((ray & 127) << 16 | probe);
    }
}
