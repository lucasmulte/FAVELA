// FAVELA (s28-gipreco): what the programs of this folder share (`gi_own.rs`): how they reach the title's views, and the
// numbers it keeps packed.
//
// A view comes as the word its table holds on this host, read from the root constants: its slot in the host's heap or,
// with bit 31 set, the place of its bytes in the title's memory, in units of 16 bytes, read through one raw view over all
// of it. WORDS: how many vectors of these constants the program reads.

cbuffer UserData : register(b0, space0) { uint4 ud[WORDS]; };

// The slot of that raw view and the last one of the heap (`gi_own.rs`, `HEAP`).
static const uint MEMORY_SLOT = 606783, LAST_SLOT = 999999;

// Where the title's view begins in the host's raw view of it (up to 12 bytes in), and the slots of the host's views.
#ifdef INLINE_SHIFTS
// (`LARP_INLINE_SHIFTS`: the word has the start over 4 in its bits 29 and 30)
uint start_of(uint word) { return (int)word < 0 ? word << 4 : word >> 29 << 2; }
uint view_of(uint word) { return min(word & 0x9FFFFFFFu, LAST_SLOT); }
#else
ByteAddressBuffer starts : register(t253, space1);
uint start_of(uint word) { return (int)word < 0 ? word << 4 : starts.Load(min(word, 2097151u) << 2); }
uint view_of(uint word) { return min(word, LAST_SLOT); }
#endif
uint slot_of(uint word) { return (int)word < 0 ? MEMORY_SLOT : view_of(word); }

float3 unpack_normal(uint n)
{
    return normalize(-1.0 + 0.00784313772 * float3(n & 255, n >> 8 & 255, n >> 16 & 255));
}

// Nine bits a colour and one exponent for the three.
float3 unpack_radiance(uint c)
{
    return exp2(float((int)(c >> 27) - 24)) * float3(c & 511, c >> 9 & 511, c >> 18 & 511);
}

uint shared_exponent(float3 c)
{
    c = clamp(c, 0.0, 65408.0);
    const uint e = 0x7F800000u & (0x07804000u + asuint(max(max(max(1.52587891e-05, c.r), c.g), c.b)));
    const uint3 m = asuint(asfloat(e) + c);
    return m.b << 18 | ((e << 4) + 0x10000000u) | m.g << 9 | (511u & m.r);
}
