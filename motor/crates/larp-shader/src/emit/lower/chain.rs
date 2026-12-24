//! `LARP_PROMOTE_BY_CHAIN`: which table places get a root constant view of their own, by what the
//! program's waits for memory lose by it, and not by how often the program reads them.
//!
//! A program waits for its longest chain of reads that hang on each other, not for their number:
//! a place read ten times beside a longer chain saves nothing as a constant view, and one read
//! once in the middle of that chain saves a whole read of memory. The root signature holds few
//! such views (3 for a mesh program, 8 for a pixel program), so which ones it holds is what counts.
//! The places are ranked by a clock of the program ([`Clock`]), one at a time, each beside those
//! already taken.
//!
//! A place may be read in other ways too (at an offset the code computes, by a vector load, its
//! size): with the switch only the reads a constant view can serve go through it
//! ([`Lower::promoted_for`]), and the others keep the view of the table's list, which the host
//! writes either way. Without the switch such a place is not promoted.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use super::{Lower, Planned, ResourceType, Role, RootType, Source, lote, lote_on};
use crate::ir::{EXEC, Inst, Reg, Value};
use crate::resource::{CODE, MEMORY, Site};

/// The cycles of the card from a read's issue to its bytes, for a read through a view of the
/// heap, of an image or of a table's list, and for one through a view bound in the root: a
/// GeForce RTX 5090 Laptop's, as this project's bench read them (351 and 154). Only what they are
/// to each other counts here.
const FAR: u32 = 351;
const NEAR: u32 = 154;
/// What a read less is worth beside the waits, in the same cycles.
const EACH: u64 = 8;
/// The rounds a loop is taken to run for each loop around it, down to [`DEEPEST`] loops.
const ROUNDS: u64 = 4;
const DEEPEST: u32 = 3;
/// A shader resource view is not promoted for less than this many cycles once no wait is left to
/// save: every bind of it costs the host an address, and where the card writes its bytes a copy.
const LEAST: u64 = 3 * EACH;

/// `LARP_PROMOTE_BY_CHAIN=1` (off by default; FAVELA 23/12): the table places promoted to root
/// constant views are chosen by the time the program's chains of reads lose by it
/// ([`Clock`]), not by their number of reads; a place the program also reads in ways no constant
/// view can serve is promoted for the reads one can; and the stage's real root signature cost
/// says how many stay, as with `LARP_PROMOTE_ROOM_EXACT`. Constant views alone, or with
/// `LARP_PROMOTE_TABLE_SRV_CB` shader resource views too. One of [`crate::SWITCHES`], so the
/// shader cache keys on it.
pub fn promote_by_chain() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::switch_on(std::env::var("LARP_PROMOTE_BY_CHAIN").ok().as_deref()))
}

thread_local! {
    /// For tests on this thread: [`promote_by_chain`] whatever the environment says.
    pub(in crate::emit) static TEST_BY_CHAIN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// The rankings of the program being translated, while a [`Kept`] lives: by what they
    /// hang on besides the program ([`Asked`]).
    static RANKINGS: RefCell<Option<Vec<(Asked, Rc<Ranking>)>>> = const { RefCell::new(None) };
}

/// [`promote_by_chain`], or a test's choice on this thread.
pub(in crate::emit) fn by_chain_wanted() -> bool {
    TEST_BY_CHAIN.with(std::cell::Cell::get).unwrap_or_else(promote_by_chain)
}

/// While it lives, a ranking made on this thread is kept for the next lowering: for the emitter
/// of one program, which lowers it again until it fits the root signature
/// (`super::super::emit_program`). Without it (tests that lower by hand) each lowering ranks.
pub(in crate::emit) struct Kept;

impl Kept {
    pub(in crate::emit) fn new() -> Self {
        RANKINGS.set(Some(Vec::new()));
        Kept
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        RANKINGS.set(None);
    }
}

/// What a ranking hangs on besides the program: the wait for a table entry's word and for a raw
/// view's shift, whether shader resource views compete, and how many places are asked for.
type Asked = (u32, u32, bool, usize);

/// A table place, (root parameter, dword), that a root constant view could serve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Candidate {
    place: (u8, u32),
    /// A shader resource view, not a constant view.
    srv: bool,
    /// The reads it would serve.
    reads: u32,
}

/// The places to promote, the first first, and how many of each kind there were to choose from.
#[derive(Debug, Default, PartialEq, Eq)]
struct Ranking {
    order: Vec<Candidate>,
    eligible: [u32; 2],
}

/// A program as the clock sees it.
///
/// A thread runs its instructions in order: it stops at the first that needs a value still on its
/// way, and the compiler can only move reads ahead within a block. So a block ends when all that
/// its instructions need has come, the next one starts there, and a value nothing in the block
/// needs may still be on its way after it.
#[derive(Default)]
struct Clock {
    /// The blocks the code reaches, in reverse postorder.
    parts: Vec<Part>,
    steps: Vec<Step>,
    /// The values the steps need and make, by number.
    values: Vec<u32>,
    /// One past the highest of [`Self::values`].
    count: usize,
}

struct Part {
    /// The blocks right before it, but over back edges, as places in [`Clock::parts`].
    after: Vec<usize>,
    steps: Range<usize>,
    /// The rounds it is taken to run ([`ROUNDS`] for each loop around it).
    rounds: u64,
}

struct Step {
    /// What it needs however it reads.
    needs: Range<usize>,
    /// What it needs besides where no constant view serves it: the descriptor.
    view: Range<usize>,
    makes: Range<usize>,
    /// The cycles from its issue to its values, where no constant view serves it.
    wait: u32,
    /// The candidate whose constant view would serve it.
    place: Option<usize>,
    /// A phi: its block does not stop for it.
    join: bool,
}

/// What [`Clock::time`] works in, kept from one use to the next.
#[derive(Default)]
struct Room {
    /// By value: when it is there, and the waits of the longest chain of reads it hangs on.
    ready: Vec<(u32, u32)>,
    /// By block: when it ends.
    ends: Vec<u32>,
}

/// The time a program takes by [`Clock::time`]: the cycles its blocks stop for memory, each by
/// its rounds, and its longest chain of reads that hang on each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Time {
    stops: u64,
    chain: u64,
}

impl Clock {
    /// The program's time with the candidates of `served` read through constant views.
    fn time(&self, served: &[bool], room: &mut Room) -> Time {
        room.ready.clear();
        room.ready.resize(self.count, (0, 0));
        room.ends.clear();
        let mut time = Time { stops: 0, chain: 0 };
        for part in &self.parts {
            let start = part.after.iter().filter_map(|&q| room.ends.get(q)).copied().max().unwrap_or(0);
            let mut end = start;
            for s in &self.steps[part.steps.clone()] {
                let is_served = s.place.is_some_and(|k| served[k]);
                let view = if is_served { s.view.start..s.view.start } else { s.view.clone() };
                let (mut at, mut chain) = (start, 0);
                for &v in self.values[s.needs.clone()].iter().chain(&self.values[view]) {
                    let (ready, reads) = room.ready[v as usize];
                    at = at.max(ready);
                    chain = chain.max(reads);
                }
                if !s.join {
                    end = end.max(at);
                }
                let wait = if is_served { 0 } else { s.wait };
                time.chain = time.chain.max(u64::from(chain + wait));
                // (a chain does not go on over a join: the reads before it are the blocks' to count)
                let made = (at + wait, if s.join { 0 } else { chain + wait });
                for &v in &self.values[s.makes.clone()] {
                    room.ready[v as usize] = made;
                }
            }
            room.ends.push(end);
            time.stops += u64::from(end - start) * part.rounds;
        }
        time
    }

    /// The first `most` of `places` to serve, by [`Self::time`]: each the one that leaves the
    /// least of the time beside those before it. Of the two halves of a [`Time`] each counts by
    /// what it is of the program's own: neither knows alone what the card stops for (the compiler
    /// moves some reads over the ends of blocks, and not others).
    fn rank(&self, places: &[Candidate], most: usize) -> Vec<Candidate> {
        let mut room = Room::default();
        let mut served = vec![false; places.len()];
        let whole = self.time(&served, &mut room);
        let least = self.time(&vec![true; places.len()], &mut room);
        let size = (whole.stops + whole.chain) / 2;
        let of = |t: Time| t.stops * size / whole.stops.max(1) + t.chain * size / whole.chain.max(1);
        let (mut now, least) = (of(whole), of(least));
        let mut order = Vec::new();
        while order.len() < most {
            // (the most worth first, then the most read, then the first place)
            type Key = (Reverse<u64>, Reverse<u32>, (u8, u32));
            let mut best: Option<(Key, usize, u64)> = None;
            for (k, c) in places.iter().enumerate() {
                if served[k] {
                    continue;
                }
                served[k] = true;
                let left = of(self.time(&served, &mut room));
                served[k] = false;
                let worth = now.saturating_sub(left) + EACH * u64::from(c.reads);
                if c.srv && worth < LEAST && now <= least {
                    continue;
                }
                let key = (Reverse(worth), Reverse(c.reads), c.place);
                if best.as_ref().is_none_or(|(b, ..)| key < *b) {
                    best = Some((key, k, left));
                }
            }
            let Some((_, k, left)) = best else { break };
            served[k] = true;
            now = left;
            order.push(places[k]);
        }
        order
    }
}

impl Lower<'_> {
    /// [`Lower::plan_promoted_cbvs`] with `LARP_PROMOTE_BY_CHAIN`: `take` places at most, of a
    /// stage that may promote `most`.
    pub(super) fn plan_by_chain(&self, most: usize, take: usize) -> Planned {
        let words = if self.words_are_constants() { 0 } else { FAR };
        let shifts = if lote_on(lote::INLINE_SHIFTS) { 0 } else { NEAR };
        let asked: Asked = (words, shifts, super::promote_srv_wanted(), most);
        let kept = RANKINGS.with_borrow(|r| r.as_ref().and_then(|r| r.iter().find(|r| r.0 == asked).map(|r| r.1.clone())));
        let ranking = kept.unwrap_or_else(|| {
            let ranking = Rc::new(self.chain_ranking(asked));
            RANKINGS.with_borrow_mut(|r| {
                if let Some(r) = r {
                    r.push((asked, ranking.clone()));
                }
            });
            ranking
        });
        let mut plan = Planned { eligible: ranking.eligible, ..Planned::default() };
        for (k, c) in ranking.order.iter().take(take).enumerate() {
            plan.regs.insert(c.place, super::super::shader::PROMOTED_CBV_BASE + k as u8);
            if c.srv {
                plan.srvs.insert(c.place);
            }
        }
        plan
    }

    /// Whether the words of table entries at fixed places are constants: root constants
    /// (`LARP_LIST_WORD_ROOT`) or the host's block of them (`LARP_LIST_BLOCK`). (A stage without
    /// the block may have room for some of them only: taken as all.)
    fn words_are_constants(&self) -> bool {
        super::list_block_wanted(self.x.native.stage)
            || super::TEST_LIST_WORD_ROOT
                .with(std::cell::Cell::get)
                .unwrap_or_else(|| super::list_word_root_for(self.x.native.stage))
    }

    /// The places a root constant view could serve, ranked ([`Clock::rank`]).
    fn chain_ranking(&self, asked: Asked) -> Ranking {
        let (places, reads) = self.candidates(asked.2);
        let srvs = places.iter().filter(|c| c.srv).count() as u32;
        let eligible = [places.len() as u32 - srvs, srvs];
        let order = if places.is_empty() { Vec::new() } else { self.clock(&reads, asked.0, asked.1).rank(&places, asked.3) };
        Ranking { order, eligible }
    }

    /// The table places a root constant view could serve, with `srv` those of shader resource
    /// views too, and the reads it would serve, each with its place's number. A place qualifies
    /// by its reads alone ([`Lower::plan_promoted_cbvs`] asks more: that it has no other use),
    /// but for one that a waterfall loop loads (each lane's own entry) or one used as both kinds.
    fn candidates(&self, srv: bool) -> (Vec<Candidate>, HashMap<Site, usize>) {
        let mut found: BTreeMap<(u8, u32), (BTreeSet<Site>, BTreeSet<Site>)> = BTreeMap::new();
        let mut banned = BTreeSet::new();
        for d in self.x.res.descriptors.iter().filter(|d| d.role != Role::Sampler) {
            for leaf in d.source.leaves() {
                if let (Source::Loaded { load, .. }, Some(place)) = (leaf, self.table_place(leaf))
                    && self.x.res.waterfall.loads.contains(load)
                {
                    banned.insert(place);
                }
            }
            let Some(place) = self.table_place(&d.source).filter(|place| place.1 % 8 == 0) else {
                continue;
            };
            let Some(inst) = self.x.p.blocks.get(d.site.0).and_then(|b| b.insts.get(d.site.1)) else {
                continue;
            };
            match self.used_kind(&d.source).map(|u| u.kind) {
                Some(ResourceType::Cbv) if super::constant_view_serves(inst) => {
                    found.entry(place).or_default().0.insert(d.site);
                }
                Some(ResourceType::Srv) if srv && super::fixed_scalar_read(inst) => {
                    found.entry(place).or_default().1.insert(d.site);
                }
                _ => {}
            }
        }
        let mut places = Vec::new();
        let mut reads = HashMap::new();
        for (place, (cbv, srv)) in found {
            if banned.contains(&place) || (!cbv.is_empty() && !srv.is_empty()) {
                continue;
            }
            let sites = if srv.is_empty() { &cbv } else { &srv };
            reads.extend(sites.iter().map(|&site| (site, places.len())));
            places.push(Candidate { place, srv: !srv.is_empty(), reads: sites.len() as u32 });
        }
        (places, reads)
    }

    /// The program's [`Clock`]: `reads` the reads a constant view could serve and their
    /// candidates, `words` and `shifts` the waits for a table entry's word and a raw view's shift.
    fn clock(&self, reads: &HashMap<Site, usize>, words: u32, shifts: u32) -> Clock {
        let p = self.x.p;
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut at = vec![usize::MAX; p.blocks.len()];
        for (n, &b) in order.iter().enumerate() {
            at[b] = n;
        }
        let rounds = rounds(p, &order, &at);
        let mut clock = Clock::default();
        for (n, &b) in order.iter().enumerate() {
            let block = &p.blocks[b];
            let first = clock.steps.len();
            for phi in &block.phis {
                let needs = clock.list(block.preds.iter().zip(&phi.args).filter(|&(&q, _)| at[q] < n).map(|(_, v)| v.0));
                let makes = clock.list([phi.value.0]);
                clock.steps.push(Step { needs, view: 0..0, makes, wait: 0, place: None, join: true });
            }
            for (i, inst) in block.insts.iter().enumerate() {
                let place = reads.get(&(b, i)).copied();
                // the values of its descriptor, where a constant view could serve it
                let from = place.and_then(|_| match self.descriptors.get(&((b, i), false)) {
                    Some(Source::Loaded { load, .. }) => Some(&p.blocks[load.0].insts[load.1]),
                    _ => None,
                });
                let of_view = |v: Value| from.is_some_and(|l| l.writes.iter().any(|w| w.1 == v));
                let operands = crate::ir::operand_reads(p, inst);
                // (the lanes that run it are no value it waits for but at a branch: the blocks say)
                let branch = inst.name().starts_with("s_cbranch");
                let counts = |r: Reg| operands.contains(&r) && (branch || !matches!(r, Reg::S(c) if c == EXEC || c == EXEC + 1));
                let needs = clock.list(inst.reads.iter().filter(|r| counts(r.0) && !of_view(r.1)).map(|r| r.1.0));
                let view = clock.list(inst.reads.iter().filter(|r| counts(r.0) && of_view(r.1)).map(|r| r.1.0));
                let makes = clock.list(inst.writes.iter().map(|w| w.1.0));
                let wait = self.wait(inst, (b, i), words, shifts);
                clock.steps.push(Step { needs, view, makes, wait, place, join: false });
            }
            let after = block.preds.iter().map(|&q| at[q]).filter(|&q| q < n).collect();
            clock.parts.push(Part { after, steps: first..clock.steps.len(), rounds: rounds[n] });
        }
        clock.count = clock.values.iter().max().map_or(0, |&v| v as usize + 1);
        clock
    }

    /// The cycles from the issue of `inst` (at `site`) to its values, read as it is without a
    /// constant view of its own.
    fn wait(&self, inst: &Inst, site: Site, words: u32, shifts: u32) -> u32 {
        if inst.writes.is_empty() {
            return 0;
        }
        let name = inst.name();
        let src = self.descriptors.get(&(site, false)).copied();
        let kind = src.and_then(|s| self.used_kind(s)).map(|u| u.kind);
        let rooted = matches!(src, Some(Source::Built { .. }));
        if name.starts_with("s_buffer_load_dword") {
            return match (rooted, kind) {
                // (a root constant view, or a table in the code)
                (true, Some(ResourceType::Srv | ResourceType::Uav)) => NEAR,
                (true, _) => 0,
                (false, Some(ResourceType::Cbv)) => FAR,
                (false, Some(_)) => FAR + shifts,
                (false, None) => FAR + NEAR,
            };
        }
        if name.starts_with("s_load_dword") {
            let Some(a) = self.scalar.get(&site) else { return 0 };
            return match a.param {
                CODE => 0,
                MEMORY => FAR,
                param => match self.x.native.layout.get(param).map(|rp| rp.root) {
                    Some(RootType::Table) if a.dynamic.is_some() => FAR,
                    Some(RootType::Table) => words,
                    _ => 0,
                },
            };
        }
        if name.starts_with("buffer_") || name.starts_with("tbuffer_") {
            return if rooted { NEAR } else { FAR + shifts };
        }
        if name.starts_with("image_") {
            return if name.starts_with("image_get_") { 0 } else { FAR };
        }
        if name.starts_with("global_") || name.starts_with("flat_") || name.starts_with("scratch_") {
            return FAR;
        }
        0
    }
}

impl Clock {
    /// Adds `values`, and says where they are. (What stands for no value is left out: its number
    /// is the highest there is, and [`Clock::time`] keeps a place for each number.)
    fn list(&mut self, values: impl IntoIterator<Item = u32>) -> Range<usize> {
        let first = self.values.len();
        self.values.extend(values.into_iter().filter(|&v| v != crate::ir::NONE.0));
        first..self.values.len()
    }
}

/// The rounds each block of `order` (reverse postorder; `at`: each block's place in it) is taken
/// to run: [`ROUNDS`] for each loop around it, by the back edges the program has.
fn rounds(p: &crate::ir::Program, order: &[usize], at: &[usize]) -> Vec<u64> {
    let mut depth = vec![0u32; order.len()];
    let mut loops: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (n, &b) in order.iter().enumerate() {
        for s in p.blocks[b].exit.successors() {
            if at[s] <= n {
                loops.entry(at[s]).or_default().push(n);
            }
        }
    }
    for (head, mut work) in loops {
        let mut inside = BTreeSet::from([head]);
        while let Some(n) = work.pop() {
            if !inside.insert(n) {
                continue;
            }
            // (a way in past the header, which a structured program does not have, stops here)
            work.extend(p.blocks[order[n]].preds.iter().map(|&q| at[q]).filter(|&q| q != usize::MAX && q > head));
        }
        for n in inside {
            depth[n] += 1;
        }
    }
    depth.into_iter().map(|d| ROUNDS.pow(d.min(DEEPEST))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock of one block a list of steps: (needs, view, makes, wait, place).
    type Line<'a> = (&'a [u32], &'a [u32], &'a [u32], u32, Option<usize>);

    fn clock(blocks: &[(&[usize], u64, &[Line])]) -> Clock {
        let mut c = Clock::default();
        for (after, rounds, lines) in blocks {
            let first = c.steps.len();
            for &(needs, view, makes, wait, place) in *lines {
                let needs = c.list(needs.iter().copied());
                let view = c.list(view.iter().copied());
                let makes = c.list(makes.iter().copied());
                c.steps.push(Step { needs, view, makes, wait, place, join: false });
            }
            c.parts.push(Part { after: after.to_vec(), steps: first..c.steps.len(), rounds: *rounds });
        }
        c.count = c.values.iter().max().map_or(0, |&v| v as usize + 1);
        c
    }

    fn cbv(dword: u32, reads: u32) -> Candidate {
        Candidate { place: (1, dword), srv: false, reads }
    }

    fn srv(dword: u32, reads: u32) -> Candidate {
        Candidate { srv: true, ..cbv(dword, reads) }
    }

    /// The place in the middle of the chain goes before the one read more often beside it.
    #[test]
    fn the_place_the_chain_hangs_on_goes_first() {
        // 0: a place read four times beside; 1: a place whose value is where an image is read
        const SIDE: [Line; 4] = [
            (&[], &[], &[10], FAR, Some(0)),
            (&[], &[], &[11], FAR, Some(0)),
            (&[], &[], &[12], FAR, Some(0)),
            (&[], &[], &[13], FAR, Some(0)),
        ];
        let mut lines = SIDE.to_vec();
        lines.push((&[], &[], &[1], FAR, Some(1)));
        lines.push((&[1], &[], &[2], FAR, None));
        lines.push((&[2, 10, 11, 12, 13], &[], &[3], 0, None));
        let c = clock(&[(&[], 1, &lines)]);
        let mut room = Room::default();
        assert_eq!(c.time(&[false, false], &mut room), Time { stops: u64::from(2 * FAR), chain: u64::from(2 * FAR) });
        assert_eq!(c.time(&[true, false], &mut room).stops, u64::from(2 * FAR));
        assert_eq!(c.time(&[false, true], &mut room).stops, u64::from(FAR));
        let places = [cbv(0, 4), cbv(8, 1)];
        assert_eq!(c.rank(&places, 1), [places[1]]);
        assert_eq!(c.rank(&places, 2), [places[1], places[0]]);
    }

    /// Of two chains as long as each other neither saves a thing alone: the first is taken for
    /// what both save.
    #[test]
    fn two_chains_side_by_side_are_both_taken() {
        let lines: &[Line] =
            &[(&[], &[], &[1], FAR, Some(0)), (&[], &[], &[2], FAR, Some(1)), (&[1, 2], &[], &[3], 0, None)];
        let c = clock(&[(&[], 1, lines)]);
        let places = [srv(0, 1), srv(8, 1)];
        assert_eq!(c.rank(&places, 2), places);
        // with one place alone in the program's way nothing is left to save, and a view read
        // once is not worth a bind
        let lines: &[Line] = &[(&[], &[], &[1], FAR, Some(0)), (&[], &[], &[2], FAR, None), (&[1, 2], &[], &[3], 0, None)];
        let c = clock(&[(&[], 1, lines)]);
        assert!(c.rank(&[srv(0, 1)], 2).is_empty());
        assert_eq!(c.rank(&[srv(0, 3)], 2), [srv(0, 3)]);
        // (a constant view is, as without the switch)
        assert_eq!(c.rank(&[cbv(0, 1)], 2), [cbv(0, 1)]);
    }

    /// A served read waits for its offset and not for its descriptor.
    #[test]
    fn a_served_read_needs_no_descriptor() {
        let lines: &[Line] = &[
            (&[], &[], &[1], FAR, None), // the entry's word
            (&[], &[], &[2], NEAR, None), // an offset
            (&[2], &[1], &[3], FAR, Some(0)),
            (&[3], &[], &[4], 0, None),
        ];
        let c = clock(&[(&[], 1, lines)]);
        let mut room = Room::default();
        assert_eq!(c.time(&[false], &mut room), Time { stops: u64::from(2 * FAR), chain: u64::from(2 * FAR) });
        assert_eq!(c.time(&[true], &mut room), Time { stops: u64::from(NEAR), chain: u64::from(FAR) });
    }

    /// Two reads one after the other in two blocks cost both waits though neither hangs on the
    /// other, and a loop's costs its rounds.
    #[test]
    fn blocks_run_one_after_the_other() {
        let a: &[Line] = &[(&[], &[], &[1], FAR, Some(0)), (&[1], &[], &[2], 0, None)];
        let b: &[Line] = &[(&[], &[], &[3], FAR, Some(1)), (&[3], &[], &[4], 0, None)];
        let c = clock(&[(&[], 1, a), (&[0], ROUNDS, b)]);
        let mut room = Room::default();
        let far = u64::from(FAR);
        assert_eq!(c.time(&[false, false], &mut room), Time { stops: far + ROUNDS * far, chain: far });
        // a value on its way while another is waited for costs nothing where it is used later
        let a: &[Line] = &[(&[], &[], &[1], FAR, Some(0)), (&[], &[], &[3], FAR, None), (&[1], &[], &[2], 0, None)];
        let b: &[Line] = &[(&[3], &[], &[4], 0, None)];
        let c2 = clock(&[(&[], 1, a), (&[0], 1, b)]);
        assert_eq!(c2.time(&[false], &mut room).stops, far);
        assert_eq!(c2.time(&[true], &mut room).stops, far);
        let places = [cbv(0, 1), cbv(8, 1)];
        assert_eq!(c.rank(&places, 1), [places[1]], "the loop's place first");
    }

    /// What stands for no value takes no place in the clock.
    #[test]
    fn no_value_takes_no_place() {
        let mut c = Clock::default();
        assert_eq!(c.list([3, crate::ir::NONE.0, 5]), 0..2);
        assert_eq!(c.values, [3, 5]);
    }

    #[test]
    fn off_unless_turned_on() {
        TEST_BY_CHAIN.set(Some(true));
        assert!(by_chain_wanted());
        TEST_BY_CHAIN.set(Some(false));
        assert!(!by_chain_wanted());
        TEST_BY_CHAIN.set(None);
        if std::env::var_os("LARP_PROMOTE_BY_CHAIN").is_none() {
            assert!(!by_chain_wanted());
        }
    }
}
