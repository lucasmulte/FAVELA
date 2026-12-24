// FAVELA (s28-gipreco, see `gi_own.rs`): sorts the rays of the screen probes by kind within each tile of 16 by 16 cells:
// adds to the tile's counts and writes every ray in its place. The equal ones of a wave go together, by its own votes;
// the program this stands for counts them one by one in the group's memory.

#define WORDS 3
#include "words.hlsl"

cbuffer FrameData : register(b128, space1) { uint4 frame[4096]; };

groupshared uint base[32];

[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID, uint t : SV_GroupIndex)
{
    const uint ray = ((group.x + ud[1].z) << 5) + t, probe = ray >> 7;
    ByteAddressBuffer probes = ResourceDescriptorHeap[slot_of(ud[1].w)];
    const uint2 record = probes.Load2(start_of(ud[1].w) + probe * 12);
    Buffer<float4> requests = ResourceDescriptorHeap[view_of(ud[2].x)];
    const uint request = asuint(requests.Load(ray).x);
    const uint2 cell = uint2(record.x & 8191, record.x >> 13 & 8191) / frame[4].z >> 4;
    const uint tile = frame[9].x * cell.y + cell.x, kind = request >> 26 & 7;
    const bool on = asfloat(record.y) >= 0 && request < 0x40000000;
    uint count = 0, rank = 0, owner = 0;
    if (on) {
        [loop] for (;;) {
            if (WaveReadLaneFirst(kind) == kind) {
                count = WaveActiveCountBits(true);
                rank = WavePrefixCountBits(true);
                owner = WaveReadLaneFirst(t);
                break;
            }
        }
        if (rank == 0) {
            RWByteAddressBuffer counts = ResourceDescriptorHeap[slot_of(ud[2].y)];
            uint before;
            counts.InterlockedAdd(start_of(ud[2].y) + (tile << 3 | kind) * 4, count, before);
            base[t] = before;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (on) {
        Buffer<float4> firsts = ResourceDescriptorHeap[view_of(ud[2].z)];
        RWBuffer<float4> sorted = ResourceDescriptorHeap[view_of(ud[2].w)];
        sorted[base[owner] + rank + asuint(firsts.Load(tile << 3 | kind).x) + (tile * frame[31].y << 15)] = asfloat((ray & 127) << 16 | probe);
    }
}
