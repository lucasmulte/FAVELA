//! The synthetic instructions of [`super::super::sites`](crate::emit::sites) as inline DXIL ray queries
//! (`AllocateRayQuery`, `TraceRayInline`, `Proceed`, `CommittedStatus`), and the counting
//! of the sites with a candidate body (diagnostics builds).
//!
//! The query of a site without a candidate body, under the instruction's lane guard:
//!
//! ```text
//! ray valid (no NaN among t min, t max, origin, direction; t min <= t max; a constant t
//!            min below +0 or -0 is traced as +0, and with LARP_RT_TMIN_CLAMP=1 a t min from a
//!            register too, max(t min, +0) <= t max: larpcity/larp 67f33f4, #3586, [`TminClamp`]):
//!     q = AllocateRayQuery(flags); TraceRayInline(q, structure, flags, mask, ray)
//!     while Proceed(q) {}      (triangles only, all opaque: no candidate to look at)
//!     hit = CommittedStatus(q) == triangle
//!     t = CommittedRayT(q)    (when an output gives it)
//! else: a miss
//! ```
//!
//! A site with a candidate body is a loop the program's own control flow makes
//! ([`sites`]' substitution); each synthetic instruction of it does one step, under its
//! lane guard:
//!
//! ```text
//! E (Trace):          q = AllocateRayQuery(flags); traced = guard and ray valid;
//!                     where traced: TraceRayInline(q, ...)
//! P (Proceed):        flag = traced and Proceed(q)        (in every lane)
//! P' (Candidate):     candidate registers and fields from q's candidate getters -> C
//! J (Commit):         where the decision register holds a commit value:
//!                     CommitNonOpaqueTriangleHit(q)        -> P
//! X' (Committed):     outputs and committed fields from q's committed getters, the
//!                     outputs' values at E where it missed -> X
//! ```

//~ ray tracing
use super::super::sites::{self, Kind, Meaning, RTAS_VIEWS, SLOT_RT_COUNTS, SLOT_RTAS, SAMPLE_DWORDS, SAMPLE_SITES, SAMPLES_AT, SAMPLES_KEPT, SITE_SAMPLES, Synthetic, Tmin, USER_RTAS};
use super::super::sites::{Field, SLOT_INSTANCES, SLOT_POOL, USER_POSITIONS};
use super::Shader;
//~ was
//use super::super::sites::{self, Kind, Meaning, RTAS_VIEWS, SLOT_RT_COUNTS, SLOT_RTAS, SAMPLE_DWORDS, SAMPLE_SITES, SAMPLES_AT, SAMPLES_KEPT, SITE_SAMPLES, SPARES, Synthetic, Tmin, USER_RTAS};
//~ end
use super::{Attr, Bin, Cast, Fields, Inst, Lower, Reg, Source, Term, V, Why, pred};
use crate::native::RootType;

/// The bytes of a material's record a shadow walk's body reads: the material's kind, its bits,
/// and its cut-out threshold ([`Lower::leaf_records`]).
const LEAF_TOLD: [u32; 3] = [0, 4, 84];
/// The bytes of a material's record [`Lower::leaf_test`] reads go up to here.
const LEAF_RECORD: u32 = 88;
/// The sampler the title's lamp shadows read a cut-out's texture with: wrapped, trilinear.
const LEAF_SAMPLER: [u32; 4] = [0, 0x00C0_0000, 0x1850_0000, 0];

/// `RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES` (`0x200`): all BLASes built by
/// `larp-gpu::rt` contain triangle geometry only (no procedural AABBs), so
/// setting this static flag lets the GPU driver/RT cores take the hardware
/// triangle-only traversal fast path. (The flags a site takes, its own and
/// those it reads from the title's registers, are never SKIP_TRIANGLES.)
const RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES: u32 = 0x200;

/// What [`Lower::ray_query`] gives.
struct Traced {
    /// Whether it hit (false in lanes it does not run).
    hit: V,
    /// The committed t (0 where it did not hit), when the site gives it.
    t: Option<V>,
}

/// A site's structure and ray ([`Lower::site_ray`]).
struct Ray {
    handle: V,
    tmax: V,
    origin: [V; 3],
    direction: [V; 3],
    tmin: V,
    /// How [`valid_ray`] takes t min.
    clamp: TminClamp,
    /// As dwords: origin, direction, t min, t max.
    ray: [V; 8],
}

/// How a site's t min is traced ([`valid_ray`]). D3D12 wants 0 <= TMin <= TMax; the console's
/// walk takes t in [t min, t max] with any t min (from a register: what it holds). Ported from
/// larpcity/larp 67f33f4 (#3586, GPL-3.0-or-later; cafeoh/PoPoGH), split here: a constant is
/// made +0 where it is not +0 or more ([`const_tmin`]), always; a register's is clamped only
/// with `LARP_RT_TMIN_CLAMP=1` ([`sites::tmin_clamp_on`]). The census of the title's walks
/// (370 sites): every constant t min +0, none negative, -0 or NaN; 291 from registers, none
/// provably negative (02737aba's, an f16 from a buffer, unknown). So by default every site
/// traces what it did before, in the very code it had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TminClamp {
    /// As given, in the code there was before the clamp: a constant of +0 or more (or one
    /// [`const_tmin`] made +0), and a register's without [`sites::tmin_clamp_on`].
    No,
    /// A register's with [`sites::tmin_clamp_on`]: below +0 (-0, negative, a negative
    /// denormal) traced and compared as +0, at run time; a NaN is not valid, as before.
    Select,
    /// A constant NaN: compared as given, so the ray is not valid and not traced (a miss):
    /// the validity there was before, kept as a choice. What the console's walk makes of it
    /// is not known: its test of t against t min may be any `v_cmp_*_f32` (`sites/find.rs`),
    /// an unordered compare or a rejection too, under which a NaN lets hits through; the
    /// census saw no NaN constant. +0 where a trace or a sample takes it (never a NaN for
    /// the driver).
    NotANumber,
}

/// The query of a site with a candidate body, from its trace at E to its committed hit at
/// X' ([`Kind::Trace`]).
pub(super) struct OpenQuery {
    rq: V,
    /// Whether the lane traced (in E's guard, with a valid ray).
    traced: V,
//~ ray tracing
    /// The ray as traced, as dwords: origin, direction, t min, t max.
    ray: [V; 8],
    /// What a query that commits one facing leaves for [`Meaning::NearestOther`].
    other: Option<V>,
}

impl<'a> Lower<'a> {
//~ was
//    /// The ray as traced, as dwords: origin, direction, t min, t max.
//    ray: [V; 8],
//}
//
//impl<'a> Lower<'a> {
//~ end
//~ ray tracing
    /// `read`'s committed-hit values from block `d`: with [`rq_branch`] read in a block of their
    /// own that only the lanes where `hit` holds enter, each joined by a phi to its value for a
    /// miss (`miss`, made only then: constants, or values made in `d` before the call); else read
    /// in `d` as they are, `miss` not called, so the translation is the one before the switch.
    /// Returns the block to go on in and the values.
    fn committed_reads(
        &mut self,
        d: usize,
        hit: V,
        read: impl FnOnce(&mut Self, usize) -> Vec<V>,
        miss: impl FnOnce(&mut Self) -> Vec<V>,
    ) -> (usize, Vec<V>) {
        if !super::rq_branch() {
            let values = read(self, d);
            return (d, values);
        }
        let (get, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(d, Term::CondBr(hit, get, join));
        let values = read(self, get);
        self.s.m.terminate(get, Term::Br(join));
        let misses = miss(self);
        debug_assert_eq!(values.len(), misses.len());
        let joined = values
            .into_iter()
            .zip(misses)
            .map(|(v, m)| {
                let ty = self.s.m.type_of(v);
                let phi = self.s.m.phi(join, ty);
                self.s.m.set_phi(phi, vec![(v, get), (m, d)]);
                phi
            })
            .collect();
        (join, joined)
    }
//~ was
//~ end

    /// A synthetic instruction of [`sites`].
    pub(super) fn synthetic(&mut self, inst: &Inst, b: usize, i: usize, s: Synthetic) -> Result<(), Why> {
        let site = sites::site(s.site).ok_or("a ray-query site not in the table")?;
        match s.kind {
            Kind::Init => {
                let zero = self.s.m.i32(0);
//~ ray tracing
                for r in s.spares() {
                    self.write_placed(inst, r, zero, None);
                }
//~ was
//                for k in 0..SPARES {
//                    self.write_placed(inst, Reg::V(s.spare + k), zero, None);
//                }
//~ end
                Ok(())
            }
            Kind::Query => {
//~ ray tracing
                if site.full() {
                    return self.full_query(inst, b, i, s, site);
                }
                let guard = self.guard(b, i)?;
                let q = self.ray_query(inst, s, site, guard)?;
//~ was
//                let guard = self.guard(b, i)?;
//                let q = self.ray_query(inst, s, site, guard)?;
//~ end
                for &(reg, meaning) in site.outputs {
                    let v = self.output(inst, reg, meaning, q.hit, q.t)?;
                    self.write_placed(inst, Reg::V(reg), v, guard);
                }
                Ok(())
            }
            Kind::Trace => self.ray_trace(inst, b, i, s, site),
            Kind::Proceed => self.ray_proceed(inst, s),
            Kind::Candidate => self.ray_candidate(inst, b, i, s, site),
            Kind::Commit => self.ray_commit(inst, b, i, s, site),
            Kind::Committed => self.ray_committed(inst, b, i, s, site),
//~ ray tracing
            Kind::Load => self.ray_load(inst, b, i, s),
            Kind::Keep | Kind::Need | Kind::Patch => self.replay_step(inst, b, i, s),
//~ end
        }
    }

    /// A step of a read repaired by replay (`sites::repair`), in every lane: [`Kind::Keep`]
    /// copies a register; [`Kind::Need`] sets SCC, for the whole wave, to whether some lane
    /// the read takes holds what the query left (the shadow not 0): of a lane that runs the
    /// read, its quad's four lanes (a quad read) or any lane (a read across the wave);
    /// [`Kind::Patch`] puts the copy's register where the shadow says, and clears the shadow.
    fn replay_step(&mut self, inst: &Inst, b: usize, i: usize, s: Synthetic) -> Result<(), Why> {
        let [x, y, z] = s.regs.ok_or("a replay step without its registers")?;
        let zero = self.s.m.i32(0);
        match s.kind {
            Kind::Keep => {
                let v = self.lane_value(inst, x);
                self.write_placed(inst, Reg::V(y), v, None);
            }
            Kind::Need => {
                let quad = y == 0;
                self.cross_lane(quad)?;
                let at = match self.guard(b, i)? {
                    Some(g) => g,
                    None => self.s.m.bool(true),
                };
                let shadow = self.lane_value(inst, x);
                let c = self.cur;
                let stale = self.s.m.cmp(c, pred::NE, shadow, zero);
                let near = if quad {
                    // (whether a lane of this lane's quad runs the read)
                    let at = self.s.m.cast(c, Cast::ZExt, at, self.s.t.i32);
                    let lane = self.lane_index();
                    let not3 = self.s.m.i32(!3);
                    let first = self.s.m.bin(c, Bin::And, lane, not3);
                    let mut any = self.s.m.bool(false);
                    for k in 0..4 {
                        let k = self.s.m.i32(k);
                        let from = self.s.m.bin(c, Bin::Or, first, k);
                        let there = self.read_lane(at, from);
                        let there = self.s.m.cmp(c, pred::NE, there, zero);
                        any = self.s.m.bin(c, Bin::Or, any, there);
                    }
                    any
                } else {
                    self.s.op(c, "waveAnyTrue", Attr::NoUnwind, self.s.t.i1, 113, &[at])
                };
                let need = self.s.m.bin(c, Bin::And, stale, near);
                let some = self.s.op(c, "waveAnyTrue", Attr::NoUnwind, self.s.t.i1, 113, &[need]);
                self.set(inst.write(Reg::Scc), super::Val::Bit(some));
            }
            Kind::Patch => {
                let (old, new, shadow) = (self.lane_value(inst, x), self.lane_value(inst, y), self.lane_value(inst, z));
                let c = self.cur;
                let stale = self.s.m.cmp(c, pred::NE, shadow, zero);
                let v = self.s.m.select(c, stale, new, old);
                self.write_placed(inst, Reg::V(x), v, None);
                self.write_placed(inst, Reg::V(z), zero, None);
            }
            _ => return Err("not a replay step"),
        }
        Ok(())
    }

    /// VGPR `r` as `inst` reads it, as an i32; 0 where it has no value (as the lanes outside a
    /// guard keep it).
    fn lane_value(&mut self, inst: &Inst, r: u8) -> V {
        match inst.read(Reg::V(r)).map(|v| self.i32_of(v)) {
            Some(Ok(x)) => x,
            _ => self.s.m.i32(0),
        }
    }

    /// The value of output `reg` with this meaning after the query: `hit` and the committed
    /// t (when the site gives it), the register's value at E read from `inst`.
    fn output(&mut self, inst: &Inst, reg: u8, meaning: Meaning, hit: V, t: Option<V>) -> Result<V, Why> {
        let (one, zero) = (self.s.m.i32(1), self.s.m.i32(0));
        Ok(match meaning {
            Meaning::Hit => self.s.m.select(self.cur, hit, one, zero),
            Meaning::Zero => zero,
            Meaning::CommittedTOrEntry => {
                let entry = inst.read(Reg::V(reg)).ok_or("an unread committed-t output")?;
                let entry = self.i32_of(entry)?;
                let t = t.ok_or("a committed-t output without the query's t")?;
                let t = self.as_int(t);
                self.s.m.select(self.cur, hit, t, entry)
            }
            _ => return Err("an output a query without a candidate body cannot give"),
        })
    }

    /// The query of site `s` in the lanes `guard` lets through ([`Traced`]). Ends in a block
    /// of its own (`self.cur`).
    fn ray_query(&mut self, inst: &Inst, s: Synthetic, site: &sites::Site, guard: Option<V>) -> Result<Traced, Why> {
        let Ray { handle, tmax, origin, direction, tmin, clamp, ray: _ } = self.site_ray(inst, s, site)?;
        let (i1, i32t, f32t, void) = (self.s.t.i1, self.s.t.i32, self.s.t.f32, self.s.t.void);
        let fls = self.s.m.bool(false);
        let no_t = self.s.m.f32(0);
        let gate = self.begin_guarded(guard);
        let c = self.cur;
        let (valid, tmin) = self.ray_valid(tmin, clamp, tmax, origin, direction);
        let (trace, walk, done, join) =
            (self.s.m.new_block(), self.s.m.new_block(), self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(c, Term::CondBr(valid, trace, join));
        let flags = self.s.m.i32(site.flags | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES);
        let rq = self.s.op(trace, "allocateRayQuery", Attr::NoUnwind, i32t, 178, &[flags]);
//~ ray tracing
        let [traced, mask] = self.flags_and_mask(inst, site, trace)?;
        let mut args = vec![rq, handle, traced, mask];
        args.extend(origin);
        args.push(tmin);
        args.extend(direction);
        args.push(tmax);
        self.s.op(trace, "rayQuery_TraceRayInline", Attr::NoUnwind, void, 179, &args);
        self.s.m.terminate(trace, Term::Br(walk));
//~ was
//        let mask = self.s.m.i32(site.mask);
//        let mut args = vec![rq, handle, flags, mask];
//        args.extend(origin);
//        args.push(tmin);
//        args.extend(direction);
//        args.push(tmax);
//        self.s.op(trace, "rayQuery_TraceRayInline", Attr::NoUnwind, void, 179, &args);
//        self.s.m.terminate(trace, Term::Br(walk));
//~ end
        // Every candidate is an opaque triangle: nothing to decide between the steps.
        let more = self.s.op(walk, "rayQuery_Proceed.i1", Attr::NoUnwind, i1, 180, &[rq]);
        self.s.m.terminate(walk, Term::CondBr(more, walk, done));
        let status = self.s.op(done, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, 184, &[rq]);
        // (COMMITTED_TRIANGLE_HIT)
        let one = self.s.m.i32(1);
        let hit = self.s.m.cmp(done, pred::EQ, status, one);
        // (CommittedRayT)
//~ ray tracing
        // (LARP_RQ_BRANCH: read only where the query hit; every reader selects on `hit`.)
        let (done_end, t) = if site.needs_t() {
            let (end, t) = self.committed_reads(
                done,
                hit,
                |l, b| vec![l.s.op(b, "rayQuery_StateScalar.f32", Attr::ReadOnly, f32t, 200, &[rq])],
                |_| vec![no_t],
            );
            (end, t.first().copied())
        } else {
            (done, None)
        };
        self.s.m.terminate(done_end, Term::Br(join));
        self.cur = join;
        let phi = self.s.m.phi(join, i1);
        self.s.m.set_phi(phi, vec![(hit, done_end), (fls, c)]);
        let mut values = vec![(phi, fls)];
        if let Some(t) = t {
            let phi_t = self.s.m.phi(join, f32t);
            self.s.m.set_phi(phi_t, vec![(t, done_end), (no_t, c)]);
            values.push((phi_t, no_t));
        }
//~ was
//        let t = site.needs_t().then(|| self.s.op(done, "rayQuery_StateScalar.f32", Attr::ReadOnly, f32t, 200, &[rq]));
//        self.s.m.terminate(done, Term::Br(join));
//        self.cur = join;
//        let phi = self.s.m.phi(join, i1);
//        self.s.m.set_phi(phi, vec![(hit, done), (fls, c)]);
//        let mut values = vec![(phi, fls)];
//        if let Some(t) = t {
//            let phi_t = self.s.m.phi(join, f32t);
//            self.s.m.set_phi(phi_t, vec![(t, done), (no_t, c)]);
//            values.push((phi_t, no_t));
//        }
//~ end
        let out = self.end_guarded(gate, &values);
        Ok(Traced { hit: out[0], t: t.map(|_| out[1]) })
    }

//~ ray tracing
    /// The ray flags and the instance mask of the trace, in block `c`: the site's, with what it
    /// takes of the title's registers at E.
    fn flags_and_mask(&mut self, inst: &Inst, site: &sites::Site, c: usize) -> Result<[V; 2], Why> {
        let (mut flags, mut mask) =
            (self.s.m.i32(site.flags | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES), self.s.m.i32(site.mask));
        if let Some((reg, bits)) = site.flags_of {
            let v = inst.read(reg).ok_or("an unread ray flags register")?;
            let v = self.i32_of(v)?;
            let bits = self.s.m.i32(bits);
            let v = self.s.m.bin(c, Bin::And, v, bits);
            flags = self.s.m.bin(c, Bin::Or, v, flags);
        }
        if let Some(reg) = site.mask_of {
            let v = inst.read(reg).ok_or("an unread instance mask register")?;
            let v = self.i32_of(v)?;
            mask = self.s.m.bin(c, Bin::And, v, mask);
        }
        Ok([flags, mask])
    }

    /// The structure site `s` traces against and its ray, as `inst` (at E) reads them.
//~ was
//    /// The structure site `s` traces against and its ray, as `inst` (at E) reads them.
//~ end
    fn site_ray(&mut self, inst: &Inst, s: Synthetic, site: &sites::Site) -> Result<Ray, Why> {
//~ ray tracing
        let handle = match site.view_at {
            // (a view picked from the view heap: the structure in the slot it reads)
            sites::ViewAt::Heap { .. } => self.heap_rtas(site.view)?,
            sites::ViewAt::Table => {
                let k = sites::view_slot(s.site).ok_or("a ray-query site not in the table")?;
                if k >= u32::from(RTAS_VIEWS) {
                    return Err("more structure views in a program than structure slots");
                }
                // The structure the site's view names: the host's, bound at `t<SLOT_RTAS + k>`; the
                // user-data dword tells the host which view that is.
                let (slot, dword) = self.rtas_view(site.view)?;
                if self.rtas_view(site.same)? != (slot, dword) {
                    return Err("two structure views taken for one");
                }
                self.host_word(RootType::Other(USER_RTAS + k), slot, dword);
                self.s.rtas_handle(SLOT_RTAS + k as u8)
            }
        };
//~ was
//        let k = sites::view_slot(s.site).ok_or("a ray-query site not in the table")?;
//        if k >= u32::from(RTAS_VIEWS) {
//            return Err("more structure views in a program than structure slots");
//        }
//        // The structure the site's view names: the host's, bound at `t<SLOT_RTAS + k>`; the
//        // user-data dword tells the host which view that is.
//        let (slot, dword) = self.rtas_view(site.view)?;
//        self.host_word(RootType::Other(USER_RTAS + k), slot, dword);
//        let handle = self.s.rtas_handle(SLOT_RTAS + k as u8);
//~ end
        let mut bits = Vec::with_capacity(8);
        for &r in &site.ray {
            let v = inst.read(Reg::V(r)).ok_or("an unread ray register")?;
            bits.push(self.i32_of(v)?);
        }
        let (tmin_bits, clamp) = match site.tmin {
            Tmin::Const(f) => {
                let (f, clamp) = const_tmin(f);
                (self.s.m.i32(f.to_bits()), clamp)
            }
            Tmin::Reg { reg, .. } => {
                let v = inst.read(Reg::V(reg)).ok_or("an unread t min register")?;
                let clamp = if sites::tmin_clamp_on() { TminClamp::Select } else { TminClamp::No };
                (self.i32_of(v)?, clamp)
            }
        };
        bits.push(tmin_bits);
        let x: Vec<V> = bits.iter().map(|&b| self.as_float(b)).collect();
        Ok(Ray {
            handle,
            tmax: x[0],
            origin: [x[1], x[2], x[3]],
            direction: [x[4], x[5], x[6]],
            tmin: x[7],
            clamp,
            // (as samples keep it: origin, direction, t min, t max)
            ray: [bits[1], bits[2], bits[3], bits[4], bits[5], bits[6], bits[7], bits[0]],
        })
    }

    /// Whether the ray is valid: every input ordered, t min <= t max (in `self.cur`).
//~ ray tracing
    /// ([`valid_ray`]: the validity and the t min to trace with.)
    fn ray_valid(&mut self, tmin: V, clamp: TminClamp, tmax: V, origin: [V; 3], direction: [V; 3]) -> (V, V) {
        valid_ray(&mut self.s, self.cur, tmin, clamp, tmax, origin, direction)
    }
//~ was
//    fn ray_valid(&mut self, tmin: V, tmax: V, origin: [V; 3], direction: [V; 3]) -> V {
//        let c = self.cur;
//        let mut valid = self.s.m.cmp(c, pred::OLE, tmin, tmax);
//        for &v in origin.iter().chain(&direction) {
//            let ordered = self.s.m.cmp(c, pred::ORD, v, v);
//            valid = self.s.m.bin(c, Bin::And, valid, ordered);
//        }
//        valid
//    }
//~ end

    /// The root parameter slot and table dword of the structure view the scalar load at
    /// `offset` reads (as `Self::view_address` takes it).
    fn rtas_view(&mut self, offset: usize) -> Result<(u8, u32), Why> {
        let at = self
            .x
            .p
            .blocks
            .iter()
            .enumerate()
            .find_map(|(b, block)| block.insts.iter().position(|i| i.machine.offset == offset).map(|i| (b, i)))
            .ok_or("a ray-query site's structure view load is gone")?;
        let a = self.scalar.get(&at).copied().ok_or("an untracked structure view load")?;
        let rp = *self.x.native.layout.get(a.param).ok_or("a structure view not in a table")?;
        if rp.root != RootType::Table || a.dynamic.is_some() || a.offset % 32 != 0 {
            return Err("a structure view not at a fixed place of a table");
        }
        Ok((rp.slot, a.offset / 4))
    }
//~ ray tracing

    /// The structure a site picks from the view heap ([`sites::ViewAt::Heap`]): a handle from the
    /// heap (`CreateHandleFromHeap`, SM 6.6) at the slot the view load at `offset` reads, its
    /// address over 32 with the heap's base taken as 0, as the lowering takes a view the code
    /// picks from the heap ([`Self::heap_index`]), annotated as a ray-tracing structure, in the
    /// current block. An index at or past the end of the title's slots (where the lowering's
    /// clamp sends it to the null `Texture2D` view there), or of the heap where only that limit
    /// is set, is the slot of the host's empty top level instead
    /// ([`sites::empty_structure_slot`]): its rays miss. The host keeps in each slot where the
    /// title put a structure's view a view of the host's own top level of that structure, made
    /// at the title's slot (`larp-gpu` `rt::show`, `rt::heap_structures`); the user-data dword
    /// of kind [`sites::USER_RTAS_HEAP`] tells it the program traces one (the shader does not
    /// read it). The load dominates E, which makes the handle ([`sites`]' `heap_views`), so its
    /// operands hold there.
    fn heap_rtas(&mut self, offset: usize) -> Result<V, Why> {
        let mut at = self.x.p.blocks.iter().enumerate().flat_map(|(b, block)| {
            block.insts.iter().enumerate().filter(|(_, i)| i.machine.offset == offset).map(move |(i, _)| (b, i))
        });
        let (Some(at), None) = (at.next(), at.next()) else {
            return Err("a structure view picked from the heap loaded at more than one place");
        };
        let a = self.scalar.get(&at).copied().ok_or("an untracked structure view load")?;
        if self.x.native.layout.get(a.param).map(|p| p.root) != Some(RootType::ResourceHeap) {
            return Err("a structure view not picked from the view heap");
        }
        let index = self.heap_index(at, 0, false)?;
        // (`heap_index` clamps the index to the title's end, so below it exactly where it was;
        // with no title's end it is not clamped, and `heap_handle` clamps it to the heap's null slot)
        let end = match crate::emit::view_title_limit() {
            0 => crate::emit::view_heap_limit(),
            end => end,
        };
        let index = if end == 0 {
            index
        } else {
            let empty = sites::empty_structure_slot();
            if empty == 0 {
                return Err("a structure view picked from the heap, and no slot of the host's empty structure told");
            }
            let c = self.cur;
            let end = self.s.m.i32(end);
            let inside = self.s.m.cmp(c, pred::IULT, index, end);
            let empty = self.s.m.i32(empty);
            self.s.m.select(c, inside, index, empty)
        };
        self.host_word(RootType::Other(sites::USER_RTAS_HEAP), 0, 0);
        let c = self.cur;
        // (the index is the wave's, an SGPR, but in a waterfall loop's load at the first lane's
        // place: each lane's own, as [`Self::handle`] takes it)
        let per_lane = self.x.res.waterfall.loads.contains(&at);
        let h = self.s.heap_handle(c, index, false, per_lane, (16, 0));
        self.s.flags |= super::super::shader::flags::RAYTRACING_TIER_1_1;
        Ok(h)
    }

    /// Whether the scalar load at `offset` is the view load of a site whose structure is picked
    /// from the view heap, in a program whose walks are host ray queries.
    pub(super) fn heap_structure_view(&self, offset: usize) -> bool {
        self.x.p.blocks.iter().flat_map(|b| &b.insts).any(|i| {
            sites::Synthetic::of(&i.machine).is_some_and(|s| {
                matches!(s.kind, Kind::Trace | Kind::Query)
                    && sites::site(s.site).is_some_and(|site| site.view == offset && site.view_at != sites::ViewAt::Table)
            })
        })
    }
//~ end

    /// A site with a candidate body, at E: allocates its query and traces the ray in the
    /// lanes of the guard whose ray is valid; diagnostics builds count them.
    fn ray_trace(&mut self, inst: &Inst, b: usize, i: usize, s: Synthetic, site: &sites::Site) -> Result<(), Why> {
        let guard = self.guard(b, i)?;
        let Ray { handle, tmax, origin, direction, tmin, clamp, mut ray } = self.site_ray(inst, s, site)?;
        let (i32t, void) = (self.s.t.i32, self.s.t.void);
        let c = self.cur;
        let flags = self.s.m.i32(site.flags | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES);
        let rq = self.s.op(c, "allocateRayQuery", Attr::NoUnwind, i32t, 178, &[flags]);
        let (valid, tmin) = self.ray_valid(tmin, clamp, tmax, origin, direction);
        if clamp != TminClamp::No {
            // (the samples keep the t min traced with)
            ray[6] = self.as_int(tmin);
        }
        let traced = match guard {
            Some(g) => self.s.m.bin(c, Bin::And, g, valid),
            None => valid,
        };
        let (trace, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(c, Term::CondBr(traced, trace, join));
//~ ray tracing
        let [given, mask] = self.flags_and_mask(inst, site, trace)?;
        let mut args = vec![rq, handle, given, mask];
        args.extend(origin);
        args.push(tmin);
        args.extend(direction);
        args.push(tmax);
        self.s.op(trace, "rayQuery_TraceRayInline", Attr::NoUnwind, void, 179, &args);
        if sites::counted() {
//~ was
//        let mask = self.s.m.i32(site.mask);
//        let mut args = vec![rq, handle, flags, mask];
//        args.extend(origin);
//        args.push(tmin);
//        args.extend(direction);
//        args.push(tmax);
//        self.s.op(trace, "rayQuery_TraceRayInline", Attr::NoUnwind, void, 179, &args);
//        if sites::counted() {
//~ end
            self.body_count(trace, s, 0);
        }
        self.s.m.terminate(trace, Term::Br(join));
        self.cur = join;
//~ ray tracing
        self.ray_queries.insert(s.site, OpenQuery { rq, traced, ray, other: None });
//~ was
//        self.ray_queries.insert(s.site, OpenQuery { rq, traced, ray });
//~ end
        Ok(())
    }

//~ ray tracing
    /// The query of a site without a body that gives all a committed hit has: the trace, the
    /// steps to its end (no candidate is committed between them, as the walk commits none)
    /// and the committed registers.
    fn full_query(&mut self, inst: &Inst, b: usize, i: usize, s: Synthetic, site: &sites::Site) -> Result<(), Why> {
        self.ray_trace(inst, b, i, s, site)?;
        let (rq, traced, _) = self.open_query(s)?;
        let i1 = self.s.t.i1;
        if let Some(front) = site.facing {
            self.one_facing(inst, s, site, front)?;
            return self.ray_committed(inst, b, i, s, site);
        }
        let (step, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(self.cur, Term::CondBr(traced, step, join));
        let more = self.s.op(step, "rayQuery_Proceed.i1", Attr::NoUnwind, i1, 180, &[rq]);
        if site.every {
            let (commit, void) = (self.s.m.new_block(), self.s.t.void);
            self.s.m.terminate(step, Term::CondBr(more, commit, join));
            self.s.op(commit, "rayQuery_CommitNonOpaqueTriangleHit", Attr::NoUnwind, void, 182, &[rq]);
            self.s.m.terminate(commit, Term::Br(step));
        } else {
            self.s.m.terminate(step, Term::CondBr(more, step, join));
        }
        self.cur = join;
        self.ray_committed(inst, b, i, s, site)
    }

    /// The steps of a query that commits the candidates of one facing (`front`) and keeps the
    /// nearest t of the others ([`Meaning::NearestOther`]).
    fn one_facing(&mut self, inst: &Inst, s: Synthetic, site: &sites::Site, front: bool) -> Result<(), Why> {
        let (rq, traced, _) = self.open_query(s)?;
        let (i1, f32t, void) = (self.s.t.i1, self.s.t.f32, self.s.t.void);
        let other = match site.outputs.iter().find(|o| o.1 == Meaning::NearestOther) {
            Some(&(reg, _)) => {
                let v = inst.read(Reg::V(reg)).ok_or("an unread output register")?;
                let v = self.i32_of(v)?;
                self.as_float(v)
            }
            None => self.s.m.f32(0),
        };
        let from = self.cur;
        let [step, candidate, commit, pass, join] = [0; 5].map(|_| self.s.m.new_block());
        self.s.m.terminate(from, Term::CondBr(traced, step, join));
        let least = self.s.m.phi(step, f32t);
        let more = self.s.op(step, "rayQuery_Proceed.i1", Attr::NoUnwind, i1, 180, &[rq]);
        self.s.m.terminate(step, Term::CondBr(more, candidate, join));
        let is_front = self.s.op(candidate, "rayQuery_StateScalar.i1", Attr::ReadOnly, i1, 191, &[rq]);
        let (yes, no) = if front { (commit, pass) } else { (pass, commit) };
        self.s.m.terminate(candidate, Term::CondBr(is_front, yes, no));
        self.s.op(commit, "rayQuery_CommitNonOpaqueTriangleHit", Attr::NoUnwind, void, 182, &[rq]);
        self.s.m.terminate(commit, Term::Br(step));
        let t = self.s.op(pass, "rayQuery_StateScalar.f32", Attr::ReadOnly, f32t, 199, &[rq]);
        let nearer = self.s.m.cmp(pass, pred::OLT, t, least);
        let nearest = self.s.m.select(pass, nearer, t, least);
        self.s.m.terminate(pass, Term::Br(step));
        self.s.m.set_phi(least, vec![(other, from), (least, commit), (nearest, pass)]);
        self.cur = join;
        let left = self.s.m.phi(join, f32t);
        self.s.m.set_phi(left, vec![(other, from), (least, step)]);
        let left = self.as_int(left);
        if let Some(q) = self.ray_queries.get_mut(&s.site) {
            q.other = Some(left);
        }
        Ok(())
    }

    /// The query of a site with a candidate body (its [`Kind::Trace`] came first: E
    /// dominates the loop).
//~ was
//    /// The query of a site with a candidate body (its [`Kind::Trace`] came first: E
//    /// dominates the loop).
//~ end
    fn open_query(&self, s: Synthetic) -> Result<(V, V, [V; 8]), Why> {
        let q = self.ray_queries.get(&s.site).ok_or("a ray query used before its trace")?;
        Ok((q.rq, q.traced, q.ray))
    }

    /// At the loop head: the proceed flag, 1 where the query has a candidate (in the lanes
    /// that traced), else 0, in every lane; diagnostics builds count the candidates.
    fn ray_proceed(&mut self, inst: &Inst, s: Synthetic) -> Result<(), Why> {
        let (rq, traced, _) = self.open_query(s)?;
        let (i1, i32t) = (self.s.t.i1, self.s.t.i32);
        let c = self.cur;
        let (step, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(c, Term::CondBr(traced, step, join));
        let more = self.s.op(step, "rayQuery_Proceed.i1", Attr::NoUnwind, i1, 180, &[rq]);
        let fls = self.s.m.bool(false);
        let mut into = vec![(fls, c), (more, step)];
        if sites::counted() {
            let count = self.s.m.new_block();
            self.s.m.terminate(step, Term::CondBr(more, count, join));
            self.body_count(count, s, 1);
            self.s.m.terminate(count, Term::Br(join));
            into.push((more, count));
        } else {
            self.s.m.terminate(step, Term::Br(join));
        }
        self.cur = join;
        let phi = self.s.m.phi(join, i1);
        self.s.m.set_phi(phi, into);
        let flag = self.s.m.cast(join, Cast::ZExt, phi, i32t);
        self.write_placed(inst, s.proceed(), flag, None);
        Ok(())
    }

    /// The field registers' values from the query's getters (`committed`: the committed
    /// hit's, else the candidate's), in [`sites::Field::slot`] order, in block `c`.
    fn query_fields(&mut self, c: usize, rq: V, committed: bool) -> Vec<V> {
        let i32t = self.s.t.i32;
        // (Candidate / Committed InstanceID, InstanceContributionToHitGroupIndex,
        // InstanceIndex, GeometryIndex, PrimitiveIndex)
        let ops: [(u32, u32); 5] = [(202, 208), (214, 215), (201, 207), (203, 209), (204, 210)];
        let mut out = Vec::with_capacity(ops.len());
        for (slot, &(candidate, commit)) in ops.iter().enumerate() {
            let op = if committed { commit } else { candidate };
            let mut v = self.s.op(c, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, op, &[rq]);
            if slot == 3 {
                // (the geometry's word holds its index from bit 8)
                let eight = self.s.m.i32(8);
                v = self.s.m.bin(c, Bin::Shl, v, eight);
            }
            out.push(v);
        }
        out
    }

    /// The triangle's barycentrics (`committed`: the committed hit's), in block `c`.
    fn query_barycentrics(&mut self, c: usize, rq: V, committed: bool) -> [V; 2] {
        let f32t = self.s.t.f32;
        let op = if committed { 194 } else { 193 };
        let (i, j) = (self.s.m.i8(0), self.s.m.i8(1));
        let bi = self.s.op(c, "rayQuery_StateVector.f32", Attr::ReadOnly, f32t, op, &[rq, i]);
        let bj = self.s.op(c, "rayQuery_StateVector.f32", Attr::ReadOnly, f32t, op, &[rq, j]);
        [bi, bj]
    }

    /// The hit kind of a triangle hit: 0xFE front face, 0xFF back face.
    fn hit_kind(&mut self, c: usize, front: V) -> V {
        let (f, k) = (self.s.m.i32(0xFE), self.s.m.i32(0xFF));
        self.s.m.select(c, front, f, k)
    }

    /// At P', under the guard: the candidate registers and the candidate's field registers.
    fn ray_candidate(&mut self, inst: &Inst, b: usize, i: usize, s: Synthetic, site: &sites::Site) -> Result<(), Why> {
        let body = site.body.as_ref().ok_or("a candidate at a site without a body")?;
        let (rq, _, _) = self.open_query(s)?;
        let (i1, f32t) = (self.s.t.i1, self.s.t.f32);
        let guard = self.guard(b, i)?;
        let gate = self.begin_guarded(guard);
        let c = self.cur;
        let zero = self.s.m.i32(0);
        let t = self.s.op(c, "rayQuery_StateScalar.f32", Attr::ReadOnly, f32t, 199, &[rq]);
        let front = self.s.op(c, "rayQuery_StateScalar.i1", Attr::ReadOnly, i1, 191, &[rq]);
        let bary = body
            .candidates
            .iter()
            .any(|o| matches!(o.1, Meaning::BaryI | Meaning::BaryJ))
            .then(|| self.query_barycentrics(c, rq, false));
        let mut regs = Vec::new();
        let mut values = Vec::new();
        for &(reg, meaning) in body.candidates {
            let v = match meaning {
                Meaning::T => self.as_int(t),
                Meaning::HitKind => self.hit_kind(c, front),
                Meaning::Hit | Meaning::Instance => self.s.m.i32(1),
                Meaning::BaryI | Meaning::BaryJ => {
                    let [bi, bj] = bary.ok_or("barycentrics not read")?;
                    self.as_int(if meaning == Meaning::BaryI { bi } else { bj })
                }
                Meaning::Zero => zero,
                Meaning::Const(k) => self.s.m.i32(k),
//~ ray tracing
                Meaning::CommittedTOrEntry | Meaning::NearestOther => {
                    return Err("a candidate register the query cannot give");
                }
//~ was
//                Meaning::CommittedTOrEntry => return Err("a candidate register the query cannot give"),
//~ end
            };
            regs.push(Reg::V(reg));
            values.push((v, zero));
        }
        for (reg, v) in s.candidate_fields().into_iter().zip(self.query_fields(c, rq, false)) {
            regs.push(reg);
            values.push((v, zero));
        }
        let out = self.end_guarded(gate, &values);
        for (reg, v) in regs.into_iter().zip(out) {
            self.write_placed(inst, reg, v, guard);
        }
        Ok(())
    }

    /// At J: `CommitNonOpaqueTriangleHit` where the decision register holds the commit
    /// value, under J's guard; diagnostics builds count the commits.
    fn ray_commit(&mut self, inst: &Inst, b: usize, i: usize, s: Synthetic, site: &sites::Site) -> Result<(), Why> {
        let body = site.body.as_ref().ok_or("a commit at a site without a body")?;
        let (rq, _, _) = self.open_query(s)?;
        let void = self.s.t.void;
        let guard = self.guard(b, i)?;
        let d = inst.read(Reg::V(body.decision)).ok_or("an unread decision register")?;
        let d = self.i32_of(d)?;
        let c = self.cur;
        let (p, value) = match body.commit {
            sites::Commit::Eq(k) => (pred::EQ, k),
            sites::Commit::Ne(k) => (pred::NE, k),
        };
        let want = self.s.m.i32(value);
        let yes = self.s.m.cmp(c, p, d, want);
        let yes = match guard {
            Some(g) => self.s.m.bin(c, Bin::And, g, yes),
            None => yes,
        };
        let (commit, join) = (self.s.m.new_block(), self.s.m.new_block());
        // `LARP_LEAF_SHADOW`: of the triangles the body takes without reading a texture, those
        // of a cut-out material are tested first
        let leaf = if sites::leaf_shadow(s.site) { self.leaf_records(body) } else { None };
        if let Some((record, stride)) = leaf {
            let test = self.s.m.new_block();
            self.s.m.terminate(c, Term::CondBr(yes, test, join));
            self.cur = test;
            self.leaf_test(rq, record, stride, commit, join)?;
        } else {
            self.s.m.terminate(c, Term::CondBr(yes, commit, join));
        }
        self.s.op(commit, "rayQuery_CommitNonOpaqueTriangleHit", Attr::NoUnwind, void, 182, &[rq]);
        if sites::counted() {
            self.body_count(commit, s, 2);
        }
        self.s.m.terminate(commit, Term::Br(join));
        self.cur = join;
        Ok(())
    }

    /// The load in `body` of the materials' records (its place, which names their buffer) and
    /// the bytes of a record, where the body reads the words [`LEAF_TOLD`] of them, one record a
    /// geometry, from one structured buffer: the form of the sun's shadow walks. None for any
    /// other body, which is left as it is.
    fn leaf_records(&self, body: &sites::Body) -> Option<((usize, usize), u32)> {
        let mut told = Vec::new();
        for (b, block) in self.x.p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if !(body.c..body.j).contains(&inst.machine.offset) || inst.name() != "buffer_load_dword" {
                    continue;
                }
                let Fields::Buffer { offset, idxen: true, offen: false, .. } = &inst.fields else {
                    continue;
                };
                let Some(k) = LEAF_TOLD.iter().position(|&o| o == u32::from(*offset)) else {
                    continue;
                };
                let Some(&src) = self.descriptors.get(&((b, i), false)) else {
                    continue;
                };
                if let Some(u) = self.used_kind(src).filter(|_| !matches!(src, Source::Built { .. })) {
                    told.push((k, (u.user_data, u.table_offset_dwords, u.stride), (b, i)));
                }
            }
        }
        let &(_, records, _) = told.iter().find(|t| t.0 == 2)?;
        let has = |k: usize| told.iter().find(|t| t.0 == k && t.1 == records).map(|t| t.2);
        let (at, _) = (has(1)?, has(0)?);
        let stride = records.2;
        (stride >= LEAF_RECORD && stride.is_multiple_of(4)).then_some((at, stride))
    }

    /// `n` dwords (1 to 4) at byte `at + k` of the raw view `h`, which begins `shift` bytes
    /// before the console's, in the current block.
    fn leaf_dwords(&mut self, h: V, shift: Option<V>, at: V, k: u32, n: u32) -> Vec<V> {
        let c = self.cur;
        let k = self.s.m.i32(k);
        let mut at = self.s.m.bin(c, Bin::Add, at, k);
        if let Some(shift) = shift {
            at = self.shifted(at, shift);
        }
        let undef = self.s.m.undef(self.s.t.i32);
        let (mask, align) = (self.s.m.i8((1u8 << n) - 1), self.s.m.i32(4));
        let r = self.s.op(c, "rawBufferLoad.f32", Attr::ReadOnly, self.s.t.res_ret, 139, &[h, at, undef, mask, align]);
        (0..n)
            .map(|k| {
                let x = self.s.m.extract(c, r, k);
                self.as_int(x)
            })
            .collect()
    }

    /// The raw view of the buffer at `index` of the view heap (each lane its own), and the bytes
    /// it begins before the console's, in the current block.
    fn leaf_view(&mut self, index: V) -> (V, Option<V>) {
        let five = self.s.m.i32(5);
        let at = self.s.m.bin(self.cur, Bin::Shl, index, five);
        let slot = self.heap_slot(RootType::ResourceHeap, at, false);
        let shift = self.shift_at(slot);
        (self.s.heap_handle(self.cur, slot, false, true, (11, 0)), Some(shift))
    }

    /// `LARP_LEAF_SHADOW` ([`sites::leaf_shadow`]), in the current block, of a triangle the body
    /// took: to `commit`, but where its material is a cut-out whose texture lets light through
    /// at the hit, to `join`, and the ray goes on.
    ///
    /// The sun's shadow walks take a triangle whose material has not bit 0x20 of its record's
    /// second word without reading any texture; the title's lamp shadows read the texture of
    /// the same records. The test is theirs, word for word as its code reads the record (bytes
    /// from the record's start), but for the texture's level:
    /// - a cut-out: a threshold (84) above 0, and none of the bits 0x3C000 of the first word;
    /// - its triangle's corners: from the buffer (12) of its indices, packed in pieces of up to
    ///   128 corners (where the sign bit of the word at 24 is set, as the sun's own code after
    ///   the hit tests it; a mesh of plain indices is taken as before);
    /// - their coordinates: from the buffer (16) of its corners, two floats, or two signed
    ///   halves times the buffer's own scale (124); in the order bit 0x40 of the second word says;
    /// - scaled (68, 72) and moved (76, 80), the alpha of the texture (52) there is at least the
    ///   threshold: a hit.
    ///
    /// The lamps take a level from the ray's width; here it is level 0, as the sun's own reads
    /// of a texture in the same bodies are (`image_sample_lz`): a coarser level's alpha under
    /// the same threshold closes or opens the leaf, and with it its shadow, with distance. The
    /// lamps' second test, of a tint (bit 18 of the first word), is left out: it needs constants
    /// this program does not have, and without it a triangle is only taken as before.
    fn leaf_test(&mut self, rq: V, record: (usize, usize), stride: u32, commit: usize, join: usize) -> Result<(), Why> {
        let (i32t, f32t) = (self.s.t.i32, self.s.t.f32);
        let src = self.descriptors.get(&(record, false)).copied().ok_or("an untracked record")?;
        let k = |l: &mut Self, x: u32| l.s.m.i32(x);
        let zero = k(self, 0);
        let c = self.cur;
        // The record's index, as the body makes it: the instance's (its low 14 bits) and the
        // geometry's (CandidateInstanceContributionToHitGroupIndex, CandidateGeometryIndex).
        let own = self.s.op(c, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, 214, &[rq]);
        let geometry = self.s.op(c, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, 203, &[rq]);
        let low = k(self, 0x3FFF);
        let own = self.s.m.bin(c, Bin::And, own, low);
        let index = self.s.m.bin(c, Bin::Add, own, geometry);
        let bytes = k(self, stride);
        let at = self.s.m.bin(c, Bin::Mul, index, bytes);
        let h = self.handle(record, src, false, (11, 0))?;
        let shift = self.view_shift(src)?;
        let told = self.leaf_dwords(h, shift, at, 0, 2);
        let packed = self.leaf_dwords(h, shift, at, 24, 1)[0];
        let threshold = self.leaf_dwords(h, shift, at, 84, 1)[0];
        let threshold = self.as_float(threshold);
        let none_of = |l: &mut Self, word: V, bits: u32| {
            let bits = l.s.m.i32(bits);
            let x = l.s.m.bin(c, Bin::And, word, bits);
            l.s.m.cmp(c, pred::EQ, x, zero)
        };
        let plain = none_of(self, told[0], 0x3C000);
        let unread = none_of(self, told[1], 0x20);
        let sign = k(self, 0x8000_0000);
        let sign = self.s.m.bin(c, Bin::And, packed, sign);
        let packed = self.s.m.cmp(c, pred::NE, sign, zero);
        let nothing = self.s.m.f32(0);
        let cut = self.s.m.cmp(c, pred::OLT, nothing, threshold);
        let mut all = self.s.m.bin(c, Bin::And, plain, unread);
        all = self.s.m.bin(c, Bin::And, all, packed);
        all = self.s.m.bin(c, Bin::And, all, cut);
        let read = self.s.m.new_block();
        self.s.m.terminate(c, Term::CondBr(all, read, commit));

        self.cur = read;
        let c = read;
        let meshes = self.leaf_dwords(h, shift, at, 12, 2);
        let texture = self.leaf_dwords(h, shift, at, 52, 1)[0];
        let place = self.leaf_dwords(h, shift, at, 68, 4);
        let and = |l: &mut Self, a: V, b: u32| {
            let b = l.s.m.i32(b);
            l.s.m.bin(c, Bin::And, a, b)
        };
        let shl = |l: &mut Self, a: V, b: u32| {
            let b = l.s.m.i32(b);
            l.s.m.bin(c, Bin::Shl, a, b)
        };
        let shr = |l: &mut Self, a: V, b: u32| {
            let b = l.s.m.i32(b);
            l.s.m.bin(c, Bin::LShr, a, b)
        };
        // The triangle's three corners: its word names a piece of the mesh and three places in
        // the piece's list of 16-bit indices.
        let (ih, is) = self.leaf_view(meshes[0]);
        let head = self.leaf_dwords(ih, is, zero, 0, 2);
        let list = shl(self, head[0], 4);
        let list = and(self, list, 0x001F_FFF0);
        let twelve = k(self, 12);
        let list = self.s.m.bin(c, Bin::Or, list, twelve);
        // (CandidatePrimitiveIndex)
        let triangle = self.s.op(c, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, 204, &[rq]);
        let four = shl(self, triangle, 2);
        let word = self.s.m.bin(c, Bin::Add, list, four);
        let word = self.leaf_dwords(ih, is, word, 0, 1)[0];
        let piece = shr(self, word, 17);
        let piece = and(self, piece, 0x7FF0);
        let piece = self.leaf_dwords(ih, is, piece, 12, 2);
        let high = shl(self, piece[0], 2);
        let high = and(self, high, 0x1_0000);
        let low = and(self, piece[1], 0xFFFF);
        let first = self.s.m.bin(c, Bin::Or, high, low);
        let first = shl(self, first, 1);
        let after = shl(self, head[1], 2);
        let first = self.s.m.bin(c, Bin::Add, first, after);
        let first = self.s.m.bin(c, Bin::Add, first, list);
        let twice = shl(self, word, 1);
        let places = [twice, shr(self, word, 6), shr(self, word, 13)];
        let corners = places.map(|p| {
            let p = and(self, p, 0xFE);
            let p = self.s.m.bin(c, Bin::Add, first, p);
            let dword = and(self, p, 0x7FFF_FFFC);
            let two = self.leaf_dwords(ih, is, dword, 0, 1)[0];
            let half = and(self, p, 2);
            let half = shl(self, half, 3);
            let one = self.s.m.bin(c, Bin::LShr, two, half);
            and(self, one, 0xFFFF)
        });
        let turned = and(self, told[1], 0x40);
        let turned = self.s.m.cmp(c, pred::NE, turned, zero);
        let corners = [
            self.s.m.select(c, turned, corners[2], corners[0]),
            corners[1],
            self.s.m.select(c, turned, corners[0], corners[2]),
        ];
        // Their texture coordinates.
        let (vh, vs) = self.leaf_view(meshes[1]);
        let form = self.leaf_dwords(vh, vs, zero, 12, 1)[0];
        let scale = self.leaf_dwords(vh, vs, zero, 124, 1)[0];
        let scale = self.as_float(scale);
        let kind = and(self, form, 15);
        let two = k(self, 2);
        let floats = self.s.m.cmp(c, pred::EQ, kind, two);
        let step = shr(self, form, 3);
        let step = and(self, step, 60);
        let start = shr(self, form, 7);
        let start = and(self, start, 0x01FF_FFFC);
        let coords = corners.map(|corner| {
            let at = self.s.m.bin(c, Bin::Mul, corner, step);
            let at = self.s.m.bin(c, Bin::Add, at, start);
            let words = self.leaf_dwords(vh, vs, at, 0, 2);
            [0u32, 1].map(|n| {
                // (a signed half as a normalized one: over 32767, the lowest code -1 too)
                let up = shl(self, words[0], 16 * (1 - n));
                let sixteen = self.s.m.i32(16);
                let half = self.s.m.bin(c, Bin::AShr, up, sixteen);
                let half = self.s.m.cast(c, Cast::SiToFp, half, f32t);
                let most = self.s.m.f32(32767f32.to_bits());
                let half = self.s.m.bin(c, Bin::SDiv, half, most);
                let least = self.s.m.f32((-1f32).to_bits());
                let half = self.binary(35, half, least);
                let half = self.s.m.bin(c, Bin::Mul, half, scale);
                let float = self.as_float(words[n as usize]);
                self.s.m.select(c, floats, float, half)
            })
        });
        // At the hit, scaled and moved as the material says.
        let [bi, bj] = self.query_barycentrics(c, rq, false);
        let one = self.s.m.f32(1f32.to_bits());
        let rest = self.s.m.bin(c, Bin::Sub, one, bi);
        let rest = self.s.m.bin(c, Bin::Sub, rest, bj);
        let uv = [0usize, 1].map(|n| {
            let mut sum = self.s.m.bin(c, Bin::Mul, coords[0][n], rest);
            for (corner, weight) in [(1, bi), (2, bj)] {
                let x = self.s.m.bin(c, Bin::Mul, coords[corner][n], weight);
                sum = self.s.m.bin(c, Bin::Add, sum, x);
            }
            let (by, to) = (self.as_float(place[n]), self.as_float(place[2 + n]));
            let x = self.s.m.bin(c, Bin::Mul, sum, by);
            self.s.m.bin(c, Bin::Add, x, to)
        });
        let entry = shl(self, texture, 5);
        let slot = self.heap_slot(RootType::ResourceHeap, entry, false);
        let texture = self.s.heap_handle(c, slot, false, true, (2, 0x409));
        let sampler = self.handle(record, &Source::Constant(LEAF_SAMPLER.to_vec()), true, (14, 0))?;
        let (fu, iu) = (self.s.m.undef(f32t), self.s.m.undef(i32t));
        let r = self.s.op(
            c,
            "sampleLevel.f32",
            Attr::ReadOnly,
            self.s.t.res_ret,
            62,
            &[texture, sampler, uv[0], uv[1], fu, fu, zero, zero, iu, nothing],
        );
        let alpha = self.s.m.extract(c, r, 3);
        let solid = self.s.m.cmp(c, pred::OGE, alpha, threshold);
        self.s.m.terminate(c, Term::CondBr(solid, commit, join));
        Ok(())
    }

    /// At X', under the guard: the outputs and the committed field registers from the
    /// committed hit, in lanes that traced; a miss elsewhere. Diagnostics builds count the
    /// hits and keep samples of them.
    fn ray_committed(&mut self, inst: &Inst, b: usize, i: usize, s: Synthetic, site: &sites::Site) -> Result<(), Why> {
        let (rq, traced, ray) = self.open_query(s)?;
        let (i1, i32t, f32t) = (self.s.t.i1, self.s.t.i32, self.s.t.f32);
        let guard = self.guard(b, i)?;
        let c = self.cur;
        let run = match guard {
            Some(g) => self.s.m.bin(c, Bin::And, g, traced),
            None => traced,
        };
        let gate = self.begin_guarded(Some(run));
        let d = self.cur;
        let status = self.s.op(d, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, 184, &[rq]);
        // (COMMITTED_TRIANGLE_HIT)
        let one = self.s.m.i32(1);
        let hit = self.s.m.cmp(d, pred::EQ, status, one);
//~ ray tracing
        // LARP_RQ_BRANCH: the committed hit's state (t, facing, barycentrics, the fields, the
        // matrix rows, the geometry) is read only where the query hit; a miss takes the values
        // below, and every reader of these selects on `hit` (the samples of a diagnostics build
        // read the raw t and facing: there a miss gives t max and front-facing false). Off, the
        // reads and the constants after them come in the order they did before the switch.
        let needs_bary = site.outputs.iter().any(|o| matches!(o.1, Meaning::BaryI | Meaning::BaryJ));
        let has_matrix = !s.matrix().is_empty();
        let miss_t = super::rq_branch().then(|| self.as_float(ray[7]));
        let (after, read) = self.committed_reads(
            d,
            hit,
            |l, b| {
                let t = l.s.op(b, "rayQuery_StateScalar.f32", Attr::ReadOnly, f32t, 200, &[rq]);
                let front = l.s.op(b, "rayQuery_StateScalar.i1", Attr::ReadOnly, i1, 192, &[rq]);
                let bary = needs_bary.then(|| l.query_barycentrics(b, rq, true));
                let mut fields = l.query_fields(b, rq, true);
                // (the object-to-world matrix's rows, where a load after the ring reads one)
                if has_matrix {
                    let rows = l.query_matrix(b, rq);
                    fields.extend(rows);
                }
                // (for the samples: the geometry index itself)
                let geometry = l.s.op(b, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, 209, &[rq]);
                let mut values = vec![t, front, geometry];
                values.extend(bary.iter().flatten().copied());
                values.extend(fields);
                values
            },
            |l| {
                let (fls, zero, no_t) = (l.s.m.bool(false), l.s.m.i32(0), l.s.m.f32(0));
                let n_bary = 2 * usize::from(needs_bary);
                let n_fields = 5 + if has_matrix { 12 } else { 0 };
                let mut m = vec![miss_t.unwrap_or(no_t), fls, zero];
                m.extend(std::iter::repeat_n(no_t, n_bary));
                m.extend(std::iter::repeat_n(zero, n_fields));
                m
            },
        );
        self.cur = after;
        let (fls, zero, no_t) = (self.s.m.bool(false), self.s.m.i32(0), self.s.m.f32(0));
        let (t, front, geometry) = (read[0], read[1], read[2]);
        let bary: Option<[V; 2]> = needs_bary.then(|| [read[3], read[4]]);
        let fields: Vec<V> = read[3 + 2 * usize::from(needs_bary)..].to_vec();
        let mut values = vec![(hit, fls), (t, no_t), (front, fls), (geometry, zero)];
        values.extend(bary.iter().flatten().map(|&v| (v, no_t)));
        values.extend(fields.iter().map(|&v| (v, zero)));
        let out = self.end_guarded(gate, &values);
//~ was
//        let t = self.s.op(d, "rayQuery_StateScalar.f32", Attr::ReadOnly, f32t, 200, &[rq]);
//        let front = self.s.op(d, "rayQuery_StateScalar.i1", Attr::ReadOnly, i1, 192, &[rq]);
//        let needs_bary = site.outputs.iter().any(|o| matches!(o.1, Meaning::BaryI | Meaning::BaryJ));
//        let bary = needs_bary.then(|| self.query_barycentrics(d, rq, true));
//        let fields = self.query_fields(d, rq, true);
//        // (for the samples: the geometry index itself)
//        let geometry = self.s.op(d, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, 209, &[rq]);
//        let (fls, zero, no_t) = (self.s.m.bool(false), self.s.m.i32(0), self.s.m.f32(0));
//        let mut values = vec![(hit, fls), (t, no_t), (front, fls), (geometry, zero)];
//        values.extend(bary.iter().flatten().map(|&v| (v, no_t)));
//        values.extend(fields.iter().map(|&v| (v, zero)));
//        let out = self.end_guarded(gate, &values);
//~ end
        let j = self.cur;
        let (hit, t, front, geometry) = (out[0], self.as_int(out[1]), out[2], out[3]);
        let bary: Vec<V> = out[4..4 + 2 * usize::from(needs_bary)].iter().map(|&v| self.as_int(v)).collect();
        let fields: Vec<V> = out[4 + 2 * usize::from(needs_bary)..].iter().map(|&v| self.s.m.select(j, hit, v, zero)).collect();
        let kind = self.hit_kind(j, front);
        let (mut regs, mut vals) = (Vec::new(), Vec::new());
        for &(reg, meaning) in site.outputs {
            let at_e = |l: &mut Self| -> Result<V, Why> {
                let v = inst.read(Reg::V(reg)).ok_or("an unread output register")?;
                l.i32_of(v)
            };
            let v = match meaning {
                Meaning::Hit | Meaning::Instance => self.s.m.select(j, hit, one, zero),
                Meaning::Zero => zero,
                Meaning::CommittedTOrEntry => {
                    let e = at_e(self)?;
                    self.s.m.select(j, hit, t, e)
                }
                Meaning::HitKind => {
                    let e = at_e(self)?;
                    self.s.m.select(j, hit, kind, e)
                }
                Meaning::BaryI | Meaning::BaryJ => {
                    let e = at_e(self)?;
                    let v = bary[usize::from(meaning == Meaning::BaryJ)];
                    self.s.m.select(j, hit, v, e)
                }
//~ ray tracing
                Meaning::NearestOther => {
                    self.ray_queries.get(&s.site).and_then(|q| q.other).ok_or("the hits of the other facing not followed")?
                }
                Meaning::T | Meaning::Const(_) => return Err("an output the committed hit cannot give"),
//~ was
//                Meaning::T => return Err("an output the committed hit cannot give"),
//~ end
            };
            regs.push(Reg::V(reg));
            vals.push(v);
        }
        regs.extend(s.committed_fields());
        vals.extend(fields.iter().copied());
        if sites::counted() {
            let (count, after) = (self.s.m.new_block(), self.s.m.new_block());
            self.s.m.terminate(j, Term::CondBr(hit, count, after));
            self.body_count(count, s, 3);
            self.s.m.terminate(count, Term::Br(after));
            self.cur = after;
//~ ray tracing
            if sites::counter_place(s.site) < SAMPLE_SITES {
//~ was
//            if s.site < SAMPLE_SITES {
//~ end
                let front = self.s.m.cast(after, Cast::ZExt, front, i32t);
                let [index, id, primitive] = [fields[2], fields[0], fields[4]];
                let geometry = self.s.m.select(after, hit, geometry, zero);
                let none = self.s.m.i32(0);
                let record: Vec<V> =
                    ray.iter().copied().chain([t, index, id, geometry, primitive, front, none, none]).collect();
                self.body_sample(s, hit, &record);
            }
        }
        for (reg, v) in regs.into_iter().zip(vals) {
            self.write_placed(inst, reg, v, guard);
        }
        Ok(())
    }

//~ ray tracing
    /// The committed hit's object-to-world matrix (`CommittedObjectToWorld3x4`), row by row,
    /// four dwords a row (the translation last), in block `c`.
    fn query_matrix(&mut self, c: usize, rq: V) -> Vec<V> {
        let (i32t, f32t) = (self.s.t.i32, self.s.t.f32);
        let mut out = Vec::with_capacity(12);
        for row in 0..3 {
            for col in 0..4 {
                let (r, k) = (self.s.m.i32(row), self.s.m.i8(col));
                let v = self.s.op(c, "rayQuery_StateMatrix.f32", Attr::ReadOnly, f32t, 188, &[rq, r, k]);
                out.push(self.s.m.cast(c, Cast::Bitcast, v, i32t));
            }
        }
        out
    }

    /// A [`Kind::Load`], under its guard: a corner of the committed triangle from the bottom
    /// level's copy of its positions ([`pool_vertex`]), or a row of the committed matrix from
    /// its registers.
    fn ray_load(&mut self, inst: &Inst, b: usize, i: usize, s: Synthetic) -> Result<(), Why> {
        let (field, _) = s.load.ok_or("a load of the committed hit without its field")?;
        let guard = self.guard(b, i)?;
        let mut from = Vec::new();
        for r in s.load_reads() {
            let v = inst.read(r).ok_or("an unread field register")?;
            from.push(self.i32_of(v)?);
        }
        let words = match field {
            Field::ObjectToWorld(_) => from,
            Field::Vertex(role) => {
                let k = sites::view_slot(s.site).ok_or("a ray-query site not in the table")?;
                if k >= u32::from(RTAS_VIEWS) {
                    return Err("more structure views in a program than structure slots");
                }
                let size = self.host_word(RootType::Other(USER_POSITIONS), 0, 0);
                let gate = self.begin_guarded(guard);
                let c = self.cur;
                // (the geometry's word holds its index from bit 8)
                let eight = self.s.m.i32(8);
                let geometry = self.s.m.bin(c, Bin::LShr, from[1], eight);
                let made = made_corner(&mut self.s, role);
                let (end, w) = pool_vertex(&mut self.s, c, size, SLOT_INSTANCES + k as u8, [from[0], geometry, from[2]], role, made);
                self.cur = end;
                let zero = self.s.m.i32(0);
                self.end_guarded(gate, &w.map(|v| (v, zero)))
            }
            _ => return Err("a load of the committed hit the query does not give"),
        };
        for (r, v) in s.load_writes().into_iter().zip(words) {
            self.write_placed(inst, r, v, guard);
        }
        Ok(())
    }

//~ end
    /// Adds 1 to cell `cell` of site `s`'s counts, in block `block`.
    fn body_count(&mut self, block: usize, s: Synthetic, cell: u32) {
        let i32t = self.s.t.i32;
        let h = self.s.root_uav_handle(SLOT_RT_COUNTS);
        let (zero, one) = (self.s.m.i32(0), self.s.m.i32(1));
//~ ray tracing
        let byte = self.s.m.i32((sites::counter_place(s.site) * 4 + cell) * 4);
//~ was
//        let byte = self.s.m.i32((s.site * 4 + cell) * 4);
//~ end
        let iu = self.s.m.undef(i32t);
        self.s.op(block, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &[h, zero, byte, iu, iu, one]);
    }

    /// A site with a candidate body, at X': where it hit, the lane's sample ([`SAMPLES_AT`])
    /// if it is among the first: `record` (the ray, the committed hit's t, instance index,
    /// instance ID, geometry, primitive and front face, two dwords 0).
    fn body_sample(&mut self, s: Synthetic, hit: V, record: &[V]) {
        let (i32t, void) = (self.s.t.i32, self.s.t.void);
        let c = self.cur;
//~ ray tracing
        let area = SAMPLES_AT + sites::counter_place(s.site) * SITE_SAMPLES;
//~ was
//        let area = SAMPLES_AT + s.site * SITE_SAMPLES;
//~ end
        let (take, store, join) = (self.s.m.new_block(), self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(c, Term::CondBr(hit, take, join));
        let h = self.s.root_uav_handle(SLOT_RT_COUNTS);
        let (iu, zero, one, four) = (self.s.m.undef(i32t), self.s.m.i32(0), self.s.m.i32(1), self.s.m.i32(4));
        let counter = self.s.m.i32(area * 4);
        let n = self.s.op(take, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &[h, zero, counter, iu, iu, one]);
        let limit = self.s.m.i32(SAMPLES_KEPT);
        let room = self.s.m.cmp(take, pred::IULT, n, limit);
        self.s.m.terminate(take, Term::CondBr(room, store, join));
        let stride = self.s.m.i32(SAMPLE_DWORDS);
        let first = self.s.m.i32(area + 1);
        let at = self.s.m.bin(store, Bin::Mul, n, stride);
        let at = self.s.m.bin(store, Bin::Add, first, at);
        let at = self.s.m.bin(store, Bin::Mul, at, four);
        let (mask, align) = (self.s.m.i8(0xF), self.s.m.i32(4));
        for (q, quad) in record.chunks(4).enumerate() {
            let off = self.s.m.i32(16 * q as u32);
            let byte = self.s.m.bin(store, Bin::Add, at, off);
            let mut args = vec![h, byte, iu];
            args.extend(quad);
            args.extend([mask, align]);
            self.s.op(store, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &args);
        }
        self.s.m.terminate(store, Term::Br(join));
        self.cur = join;
    }
}
//~ ray tracing

/// The corner `role` of a triangle where the bottom level has no copy of its positions: those
/// of a triangle in the xy plane, (0, 0, 0), (1, 0, 0), (0, 1, 0), as `i32` words (a normal
/// made from them is finite).
fn made_corner(s: &mut Shader, role: u8) -> [V; 3] {
    let one = 1f32.to_bits();
    let xyz = match role {
        1 => [one, 0, 0],
        2 => [0, one, 0],
        _ => [0, 0, 0],
    };
    xyz.map(|w| s.m.i32(w))
}

/// A constant t min as traced, and how ([`TminClamp`]): +0 or more as given; -0 or below +0
/// (a negative denormal, -inf) as +0; a NaN as given, [`TminClamp::NotANumber`]. -0 is +0 to
/// the walk's tests too; a negative one would let the walk take a t below +0, which D3D12's
/// TraceRayInline does not (the census saw none).
fn const_tmin(f: f32) -> (f32, TminClamp) {
    if f.is_nan() {
        (f, TminClamp::NotANumber)
    } else if tmin_may_be_negative(f) {
        (0.0, TminClamp::No)
    } else {
        (f, TminClamp::No)
    }
}

/// Whether a constant t min is not one of +0 or more (-0, negative, NaN): what 67f33f4 clamps.
fn tmin_may_be_negative(f: f32) -> bool {
    !(f >= 0.0 && !f.is_sign_negative())
}

/// Whether a ray is valid, in block `c`: t min <= t max and every input ordered (a NaN
/// anywhere, or t min past t max, is a miss: the query is not traced); and the t min to
/// trace with ([`TminClamp`]: as given but with `Select`, and +0 for a constant NaN).
///
/// With [`TminClamp::Select`], a t min below +0 (-0, negative, a negative denormal) is traced
/// from +0 and compared as +0. Ported from larpcity/larp 67f33f4 (#3586, GPL-3.0-or-later;
/// cafeoh/PoPoGH): `fcmp ogt` and a `select`, not `FMax`, so every driver gives +0 (some give
/// -0 for `FMax(0, -0)`). With [`TminClamp::No`], the code there was before it.
fn valid_ray(s: &mut Shader, c: usize, tmin: V, clamp: TminClamp, tmax: V, origin: [V; 3], direction: [V; 3]) -> (V, V) {
    let (mut valid, traced) = match clamp {
        TminClamp::No => (s.m.cmp(c, pred::OLE, tmin, tmax), tmin),
        TminClamp::Select => {
            let ordered = s.m.cmp(c, pred::ORD, tmin, tmin);
            let zero = s.m.f32(0);
            let positive = s.m.cmp(c, pred::OGT, tmin, zero);
            let clamped = s.m.select(c, positive, tmin, zero);
            let in_order = s.m.cmp(c, pred::OLE, clamped, tmax);
            (s.m.bin(c, Bin::And, ordered, in_order), clamped)
        }
        TminClamp::NotANumber => {
            let valid = s.m.cmp(c, pred::OLE, tmin, tmax);
            (valid, s.m.f32(0))
        }
    };
    for &v in origin.iter().chain(&direction) {
        let ordered = s.m.cmp(c, pred::ORD, v, v);
        valid = s.m.bin(c, Bin::And, valid, ordered);
    }
    (valid, traced)
}

/// Dwords of a record of [`probe`].
pub(in crate::emit) const PROBE_DWORDS: u32 = 32;

/// A compute program of ours, for the card's test of the queries (`larp-gpu` `rt`): what the
/// lowering of a site whose hit's corners and rows are loaded makes, alone. 64 threads; thread
/// `i` reads ray `i` of the root SRV `t1` (`ROOT_CBV_SPACE`; 12 dwords: origin, t min,
/// direction, t max, ray flags, instance mask, two unused), and, where it is valid
/// ([`valid_ray`]), traces it against the structure at `t<SLOT_RTAS>`, committing every
/// candidate. It writes [`PROBE_DWORDS`] at `u2`: hit, t, InstanceIndex, GeometryIndex,
/// PrimitiveIndex, front face, two 0; the three corners ([`pool_vertex`], from the pool
/// `u<SLOT_POOL>` of `pool_bytes` and the instance array `u<SLOT_INSTANCES>`); the three rows
/// of the object-to-world matrix; five 0. A ray that is not valid writes 0s.
pub(in crate::emit) fn probe(pool_bytes: u32) -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([64, 1, 1]);
    let c = s.entry;
    let (i1, i32t, f32t, void, res) = (s.t.i1, s.t.i32, s.t.f32, s.t.void, s.t.res_ret);
    let x = s.m.i32(0);
    let id = s.op(c, "threadId.i32", Attr::ReadNone, i32t, 93, &[x]);
    let rays = s.root_srv_handle(1);
    let out = s.root_uav_handle(2);
    let handle = s.rtas_handle(SLOT_RTAS);
    let iu = s.m.undef(i32t);
    let (mask4, align) = (s.m.i8(0xF), s.m.i32(4));
    let k48 = s.m.i32(48);
    let base = s.m.bin(c, Bin::Mul, id, k48);
    let mut w = Vec::with_capacity(12);
    for q in 0..3 {
        let off = s.m.i32(16 * q);
        let at = s.m.bin(c, Bin::Add, base, off);
        let r = s.op(c, "rawBufferLoad.f32", Attr::ReadOnly, res, 139, &[rays, at, iu, mask4, align]);
        for k in 0..4 {
            let f = s.m.extract(c, r, k);
            w.push(f);
        }
    }
    let int = |s: &mut Shader, b: usize, v: V| s.m.cast(b, Cast::Bitcast, v, i32t);
    let (origin, tmin, direction, tmax) = ([w[0], w[1], w[2]], w[3], [w[4], w[5], w[6]], w[7]);
    let (flags, mask) = (int(&mut s, c, w[8]), int(&mut s, c, w[9]));
    // (the card test's rays as given: no clamp)
    let (valid, tmin) = valid_ray(&mut s, c, tmin, TminClamp::No, tmax, origin, direction);
    let [trace, walk, commit, done, miss, join] = [0; 6].map(|_| s.m.new_block());
    s.m.terminate(c, Term::CondBr(valid, trace, miss));
    let fixed = s.m.i32(RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES);
    let rq = s.op(trace, "allocateRayQuery", Attr::NoUnwind, i32t, 178, &[fixed]);
    let given = s.m.bin(trace, Bin::Or, flags, fixed);
    let mut args = vec![rq, handle, given, mask];
    args.extend(origin);
    args.push(tmin);
    args.extend(direction);
    args.push(tmax);
    s.op(trace, "rayQuery_TraceRayInline", Attr::NoUnwind, void, 179, &args);
    s.m.terminate(trace, Term::Br(walk));
    let more = s.op(walk, "rayQuery_Proceed.i1", Attr::NoUnwind, i1, 180, &[rq]);
    s.m.terminate(walk, Term::CondBr(more, commit, done));
    s.op(commit, "rayQuery_CommitNonOpaqueTriangleHit", Attr::NoUnwind, void, 182, &[rq]);
    s.m.terminate(commit, Term::Br(walk));
    let status = s.op(done, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, 184, &[rq]);
    let one = s.m.i32(1);
    let hit = s.m.cmp(done, pred::EQ, status, one);
    let hit = s.m.cast(done, Cast::ZExt, hit, i32t);
    let t = s.op(done, "rayQuery_StateScalar.f32", Attr::ReadOnly, f32t, 200, &[rq]);
    let t = int(&mut s, done, t);
    let [index, geometry, primitive] =
        [207, 209, 210].map(|op| s.op(done, "rayQuery_StateScalar.i32", Attr::ReadOnly, i32t, op, &[rq]));
    let front = s.op(done, "rayQuery_StateScalar.i1", Attr::ReadOnly, i1, 192, &[rq]);
    let front = s.m.cast(done, Cast::ZExt, front, i32t);
    let mut rows = Vec::with_capacity(12);
    for row in 0..3 {
        for col in 0..4 {
            let (r, k) = (s.m.i32(row), s.m.i8(col));
            let v = s.op(done, "rayQuery_StateMatrix.f32", Attr::ReadOnly, f32t, 188, &[rq, r, k]);
            rows.push(int(&mut s, done, v));
        }
    }
    let size = s.m.i32(pool_bytes);
    let mut at = done;
    let mut corners = Vec::with_capacity(9);
    for role in 0..3 {
        let made = made_corner(&mut s, role);
        let (next, words) = pool_vertex(&mut s, at, size, SLOT_INSTANCES, [index, geometry, primitive], role, made);
        corners.extend(words);
        at = next;
    }
    let zero = s.m.i32(0);
    let mut record = vec![hit, t, index, geometry, primitive, front, zero, zero];
    record.extend(corners);
    record.extend(rows);
    record.resize(PROBE_DWORDS as usize, zero);
    let store = |s: &mut Shader, b: usize, record: &[V]| {
        let k = s.m.i32(PROBE_DWORDS * 4);
        let first = s.m.bin(b, Bin::Mul, id, k);
        for (q, quad) in record.chunks(4).enumerate() {
            let off = s.m.i32(16 * q as u32);
            let byte = s.m.bin(b, Bin::Add, first, off);
            let mut args = vec![out, byte, iu];
            args.extend(quad);
            args.extend([mask4, align]);
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &args);
        }
    };
    store(&mut s, at, &record);
    s.m.terminate(at, Term::Br(join));
    store(&mut s, miss, &vec![zero; PROBE_DWORDS as usize]);
    s.m.terminate(miss, Term::Br(join));
    s.m.terminate(join, Term::Ret);
    s.finish()
}

// Ported from Darner (`crates/darner-shader/src/emit/rayquery.rs`, `pool_vertex`), GPL-3.0,
// by the Darner contributors (with the VIctory-NVIDIA-HWRT chain before them); the pool's
// layout it reads is CNF-Larp's (`larp-gpu` `rt`, GPL-3.0). Adapted to this tree: the pool
// and the instance arrays at our root UAVs ([`SLOT_POOL`], [`SLOT_INSTANCES`]), the pool's
// bytes in a user-data dword of ours ([`USER_POSITIONS`]).
/// Corner `role` (0 to 2) of a hit triangle as the host's pool of positions holds it
/// ([`SLOT_POOL`]), as `i32` words, from `block` on. `ids` are the hit's instance, geometry and
/// primitive indices, `size` the pool's bytes ([`USER_POSITIONS`]), `array` the root UAV of
/// the instance array of the structure traced. Where there is no copy (no pool bound, an
/// instance's dword of `u32::MAX`, a copy's header or triangle not inside the pool, a
/// geometry or triangle past the copy's counts) the words are `made`. Nothing is read where
/// `size` is 0; every pool read is clamped into the pool, so a wrong offset gives a wrong
/// corner, never a read past it. Returns the block after the read and the words.
fn pool_vertex(s: &mut Shader, block: usize, size: V, array: u8, ids: [V; 3], role: u8, made: [V; 3]) -> (usize, [V; 3]) {
    /// `n` dwords at byte `at` of `h` (raw), as `i32`; with `size`, an `at` past
    /// `size - 4n` reads at 0.
    fn load(s: &mut Shader, c: usize, h: V, at: V, n: u8, size: Option<V>) -> [V; 3] {
        let at = match size {
            Some(size) => {
                let room = s.m.i32(4 * u32::from(n));
                let last = s.m.bin(c, Bin::Sub, size, room);
                let inside = s.m.cmp(c, pred::IULE, at, last);
                let zero = s.m.i32(0);
                s.m.select(c, inside, at, zero)
            }
            None => at,
        };
        let (res, i32t) = (s.t.res_ret, s.t.i32);
        let (iu, mask, align) = (s.m.undef(i32t), s.m.i8((1 << n) - 1), s.m.i32(4));
        let r = s.op(c, "rawBufferLoad.f32", Attr::ReadOnly, res, 139, &[h, at, iu, mask, align]);
        let mut w = [iu; 3];
        for (k, w) in w.iter_mut().enumerate().take(usize::from(n)) {
            let f = s.m.extract(c, r, k as u32);
            *w = s.m.cast(c, Cast::Bitcast, f, i32t);
        }
        w
    }
    let zero = s.m.i32(0);
    // (a pool under 16 bytes holds no copy: `size - 12` below would wrap)
    let least = s.m.i32(16);
    let bound = s.m.cmp(block, pred::IUGE, size, least);
    let (c, join) = (s.m.new_block(), s.m.new_block());
    s.m.terminate(block, Term::CondBr(bound, c, join));
    let pool = s.root_uav_handle(SLOT_POOL);
    let array = s.root_uav_handle(array);
    let [instance, geometry, primitive] = ids;
    let (k2, k4, k8, k36) = (s.m.i32(2), s.m.i32(4), s.m.i32(8), s.m.i32(36));
    // The copy of the instance's bottom level: its header inside the pool (`u32::MAX` is not,
    // the pool being under 4 GiB).
    let at = s.m.bin(c, Bin::Shl, instance, k2);
    let [offset, ..] = load(s, c, array, at, 1, None);
    let last = s.m.bin(c, Bin::Sub, size, k8);
    let copy = s.m.cmp(c, pred::IULE, offset, last);
    let base = s.m.select(c, copy, offset, zero);
    // dword 0: G, the geometries; dword 1 + g: geometry g's first triangle; dword G + 1: the
    // triangles.
    let [geometries, ..] = load(s, c, pool, base, 1, Some(size));
    let has_geometry = s.m.cmp(c, pred::IULT, geometry, geometries);
    let g = s.m.select(c, has_geometry, geometry, zero);
    let g4 = s.m.bin(c, Bin::Shl, g, k2);
    let at = s.m.bin(c, Bin::Add, base, k4);
    let at = s.m.bin(c, Bin::Add, at, g4);
    let [first, ..] = load(s, c, pool, at, 1, Some(size));
    let header = s.m.bin(c, Bin::Shl, geometries, k2);
    let header = s.m.bin(c, Bin::Add, base, header);
    let at = s.m.bin(c, Bin::Add, header, k4);
    let [triangles, ..] = load(s, c, pool, at, 1, Some(size));
    let n = s.m.bin(c, Bin::Add, first, primitive);
    let in_copy = s.m.cmp(c, pred::IULT, n, triangles);
    let no_wrap = s.m.cmp(c, pred::IUGE, n, first);
    // Triangle n at 4 * (G + 2) + 36 * n of the copy: three float3.
    let tri = s.m.bin(c, Bin::Mul, n, k36);
    let at = s.m.bin(c, Bin::Add, header, k8);
    let at = s.m.bin(c, Bin::Add, at, tri);
    let vertex = s.m.i32(12 * u32::from(role));
    let at = s.m.bin(c, Bin::Add, at, vertex);
    let k12 = s.m.i32(12);
    let last = s.m.bin(c, Bin::Sub, size, k12);
    let in_pool = s.m.cmp(c, pred::IULE, at, last);
    let ok = s.m.bin(c, Bin::And, copy, has_geometry);
    let ok = s.m.bin(c, Bin::And, ok, in_copy);
    let ok = s.m.bin(c, Bin::And, ok, no_wrap);
    let ok = s.m.bin(c, Bin::And, ok, in_pool);
    let read = load(s, c, pool, at, 3, Some(size));
    let words: [V; 3] = std::array::from_fn(|k| s.m.select(c, ok, read[k], made[k]));
    s.m.terminate(c, Term::Br(join));
    let i32t = s.t.i32;
    let out = std::array::from_fn(|k| {
        let phi = s.m.phi(join, i32t);
        s.m.set_phi(phi, vec![(words[k], c), (made[k], block)]);
        phi
    });
    (join, out)
}
//~ end

// Tests ported from larpcity/larp 67f33f4 (#3586, GPL-3.0-or-later; cafeoh/PoPoGH), adapted
// to the split of [`TminClamp`].
#[cfg(test)]
mod tmin_tests {
    use super::{Shader, Term, TminClamp, const_tmin, tmin_may_be_negative, valid_ray};

    #[test]
    fn only_a_constant_t_min_of_plus_zero_or_more_goes_unclamped() {
        for f in [0.0f32, 1e-3, 1.0, f32::MIN_POSITIVE, f32::INFINITY] {
            assert!(!tmin_may_be_negative(f), "{f}");
            let (t, clamp) = const_tmin(f);
            assert_eq!((t.to_bits(), clamp), (f.to_bits(), TminClamp::No), "{f}");
        }
        for f in [-0.0f32, -1e-3, -f32::MIN_POSITIVE, -1e-45, f32::NEG_INFINITY] {
            assert!(tmin_may_be_negative(f), "{f}");
            let (t, clamp) = const_tmin(f);
            assert_eq!((t.to_bits(), clamp), (0, TminClamp::No), "{f}: traced as +0");
        }
        assert!(tmin_may_be_negative(f32::NAN));
        let (t, clamp) = const_tmin(f32::NAN);
        assert!(t.is_nan(), "a NaN compared as given: not valid");
        assert_eq!(clamp, TminClamp::NotANumber);
    }

    #[test]
    fn the_clamp_traces_a_new_t_min_and_no_clamp_the_given_one() {
        let mut s = Shader::new(false);
        let c = s.entry;
        let f32t = s.t.f32;
        let [tmin, tmax, o0, o1, o2, d0, d1, d2] = [0; 8].map(|_| s.m.undef(f32t));
        let (_, kept) = valid_ray(&mut s, c, tmin, TminClamp::No, tmax, [o0, o1, o2], [d0, d1, d2]);
        assert_eq!(kept, tmin);
        let (_, clamped) = valid_ray(&mut s, c, tmin, TminClamp::Select, tmax, [o0, o1, o2], [d0, d1, d2]);
        assert_ne!(clamped, tmin);
        assert_eq!(s.m.type_of(clamped), f32t);
        let nan = s.m.f32(f32::NAN.to_bits());
        let (_, zero) = valid_ray(&mut s, c, nan, TminClamp::NotANumber, tmax, [o0, o1, o2], [d0, d1, d2]);
        assert_eq!(zero, s.m.f32(0), "a constant NaN traced as +0");
    }

    /// The validity of a ray of a constant NaN t min, written out (a branch on it in a
    /// module of nothing else), and the t min traced: `clamp`'s, and the module's +0 and NaN.
    fn nan_ray(clamp: TminClamp) -> (Vec<u8>, super::V, super::V, super::V) {
        let mut s = Shader::new(false);
        let c = s.entry;
        let f32t = s.t.f32;
        let [tmax, o0, o1, o2, d0, d1, d2] = [0; 7].map(|_| s.m.undef(f32t));
        let nan = s.m.f32(f32::NAN.to_bits());
        let (valid, traced) = valid_ray(&mut s, c, nan, clamp, tmax, [o0, o1, o2], [d0, d1, d2]);
        // (the +0 NotANumber makes, made by the others too: the same constants in each)
        let zero = s.m.f32(0);
        let (yes, no) = (s.m.new_block(), s.m.new_block());
        s.m.terminate(c, Term::CondBr(valid, yes, no));
        s.m.terminate(yes, Term::Ret);
        s.m.terminate(no, Term::Ret);
        (s.m.write(), traced, zero, nan)
    }

    /// A constant NaN t min keeps the validity there was before the clamp: the very
    /// instructions [`TminClamp::No`] writes for it (`OLE` of the NaN and t max, so not valid,
    /// not traced), not the clamp's (whose `ORD` would say the same, but whose compare of a
    /// +0 would not); only the t min traced differs, +0 for the driver.
    #[test]
    fn a_constant_nan_t_min_is_as_valid_as_before() {
        let (before, traced, _, nan) = nan_ray(TminClamp::No);
        assert_eq!(traced, nan);
        let (not_a_number, traced, zero, _) = nan_ray(TminClamp::NotANumber);
        assert_eq!(traced, zero, "traced as +0");
        assert_eq!(not_a_number, before, "the validity of a constant NaN: the compare there was");
        let (select, ..) = nan_ray(TminClamp::Select);
        assert_ne!(select, before, "the clamp's compares are others");
    }
}
