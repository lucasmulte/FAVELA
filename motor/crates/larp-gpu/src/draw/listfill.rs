// SPDX-License-Identifier: GPL-3.0-or-later
// Motor FAVELA, frente listas de tabela mais baratas (22/12/2026). Desenho e codigo nossos, menos
// tres ideias do VODKA 0.9.0 (GPL-3.0, ver CREDITOS.md), escritas de novo aqui: ler os registros de
// uma tabela uma vez so, pedir adiante a linha por onde cada vista e achada, e segurar a copia do
// heap alimentado uma vez por montagem.
//
//! What a build of a table's list asks once, or not at all
//! (`LARP_LIST_STEADY`, `LARP_LIST_ONE_READ`: both off unless given).
//!
//! The title fills a table anew for nearly every draw, so a list of host
//! view slots is built at nearly every bind ([`State::stand`]): some 15,000
//! lists a frame, of some 125,000 entries, on the eight recording threads.
//! A list built from the one before keeps a quarter of its entries; the
//! others are found one by one.
//!
//! **A use that owes nothing** (`LARP_LIST_STEADY`). Half of what the binds
//! asked of `readable` was of views of the textures the title streams, for
//! which it does nothing and has no steady answer to give: their entries
//! stayed owed for good, and were asked again at every build, at every bind
//! of a list that stood, and by every stage. That a use of such a view owes
//! its list nothing is known when the view is made and never changes
//! (`stage`, `Kept::owes_nothing`), so the word its entry is found by says
//! it beside the slot (`stage::Quick::nothing`): one load names the slot, at
//! its first sight in a list too, and the list owes nothing for it.
//!
//! **One read of the table** (`LARP_LIST_ONE_READ`). A build of a transient
//! table reads its records first, each once, and asks the processor for the
//! word each staged view will be found by ([`Fill::read_whole`]). What a
//! record names by itself then needs no look: constants and a view's bytes
//! in the fed heap are their place there, a subtraction ([`units_in`]), with
//! the heap's one copy held once a build. The views a record names by its
//! words alone, found in a map under a lock at every entry, are remembered
//! ahead of it ([`Known`]). And what a bind reads of the pipeline's plan for
//! a table lies in one place ([`Slim`]).
//!
//! **Why no old answer is used.** A transient table is written by the
//! title's own fill, on the thread that binds it and before the bind, and by
//! nothing after it: the note of that fill, by the table's address, is what
//! describes the table at all (`crate::tablefill`). So its records, read
//! once as the build begins, are what any later look would read. A
//! persistent table may be written at any time, through
//! `crate::descriptor::copy_simple`: its records are read as without the
//! switch, one by one, each whole. A staged view's slot is the record's while
//! its entry's word answers for the record's generation; a view that ends has
//! that word cleared first, its slot then waits for every list live at the
//! time (`stage`, "The order of lists"), and `stage::moved`, under which a
//! list stands, moves. [`Known`] answers under that count, the state's serial
//! among the live lists and the frame. The places of constants and bytes
//! stand for the run (`HostHeap::heap_view`).
//!
//! `LARP_LIST_CHECK` compares each of these answers with what the path
//! without the switches finds for the same entry, and that is the one used:
//! counted, the first differences said ([`Fill::compared`]). Compared too are
//! what a later read at a slot remembered answers ([`State::read_checked`])
//! and what [`Slim`] says of the plan ([`Fill::plan_of`]). Two things have no
//! answer to compare: what is asked for ahead (`stage::ahead`), and that the
//! fed heap's copy is held once for a list (there is one such copy). The bind
//! goes on without the switches, so its pictures are those of the path
//! without them: what the switches draw, only pictures made without the check
//! show.

use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;

use super::*;
use crate::alternate::{self, Switch};
use crate::descriptor::host::HostHeap;
use crate::descriptor::stage::{self, Quick};
use crate::descriptor::{Names, Record, names_in};
use crate::pipeline::host::TablePlan;
use crate::tablefill;

/// `LARP_LIST_STEADY` (read once, off by default): the word a staged view's
/// entry is found by says that a use of the view owes a list nothing. Said
/// too where a measured route may turn the switch; whether it is heeded is
/// [`steady_now`].
pub(crate) fn steady() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = alternate::wanted(Switch::ListSteady, larp_core::switch::on("LARP_LIST_STEADY"));
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "table lists: the entry of a texture the title streams is named with one load and owes nothing more \
                 (LARP_LIST_STEADY)"
            );
        }
        on
    })
}

/// Whether a view whose entry says so ([`steady`]) owes a list nothing now.
#[inline]
pub(crate) fn steady_now() -> bool {
    alternate::now(Switch::ListSteady)
}

/// `LARP_LIST_ONE_READ` (read once, off by default): a list is built from
/// one read of its table's records. The pipelines' short plans ([`Slim`]) are
/// made too where a measured route may turn the switch; whether a bind goes
/// by it is [`Fill::on`].
pub(crate) fn one_read() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = alternate::wanted(Switch::ListOneRead, larp_core::switch::on("LARP_LIST_ONE_READ"));
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "table lists: built from one read of their tables, constants and bytes of the fed heap named by their \
                 place (LARP_LIST_ONE_READ)"
            );
        }
        on
    })
}

/// `LARP_LIST_CHECK` (read once, off by default), of the two above.
fn checks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_LIST_CHECK") && (steady() || one_read());
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "table lists: every answer of LARP_LIST_STEADY and LARP_LIST_ONE_READ is compared with the path without \
                 them, which is the one used (LARP_LIST_CHECK)"
            );
        }
        on
    })
}

// ----- Counts -----

/// What the binds count, by place in [`COUNT`]. Lists built from one read of
/// their table, and their entries; of those, constants and views' bytes
/// named by their place, null constant views, and entries found on the path
/// without the switch. Then the entries, of any list, whose view's use owes
/// nothing, and those whose slot was remembered by the record's words.
const LISTS: usize = 0;
const ENTRIES: usize = 1;
const CONSTANTS: usize = 2;
const BYTES: usize = 3;
const NULLS: usize = 4;
const BEFORE: usize = 5;
const NOTHING: usize = 6;
const WORDS: usize = 7;
/// `LARP_LIST_CHECK`: what was compared, by [`WAY_WORDS`], then what of it
/// differed.
const COMPARED: usize = 8;
const DIFFERENT: usize = COMPARED + WAYS;
const COUNTS: usize = DIFFERENT + WAYS;

/// The answers that are compared: a record read once, the word of an entry
/// named by its bytes' place, a use that owes nothing, a slot remembered, a
/// later read at such a slot, what a bind reads of its stage's plan.
const RECORD: usize = 0;
const PLACE: usize = 1;
const OWES: usize = 2;
const KNOWN: usize = 3;
const READ: usize = 4;
const PLAN: usize = 5;
const WAYS: usize = 6;
const WAY_WORDS: [&str; WAYS] = [
    "records read once",
    "words by their bytes' place",
    "uses that owe nothing",
    "slots known by their records' words",
    "reads at slots so known",
    "plans read in one place",
];

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// A state tells its counts after this many binds of a stage's tables: at
/// every bind the recording threads would pass one line of memory between
/// them.
const TOLD: u32 = 256;
/// The most records a state keeps room for between tables.
const RECORDS_KEPT: usize = 1024;

/// The report's lines, per frame; none with both switches off.
pub(crate) fn line(frames: f64) {
    if !steady() && !one_read() {
        return;
    }
    let n: [f64; COUNTS] = std::array::from_fn(|at| COUNT[at].swap(0, Relaxed) as f64 / frames);
    tracing::info!(
        target: "larp_gpu::host",
        "table lists per frame: {:.0} entries of textures the title streams named with one load, owing nothing \
         (LARP_LIST_STEADY); {:.0} lists built from one read of their tables, {:.0} entries: {:.0} constants and {:.0} \
         views' bytes named by their place, {:.0} null constant views, {:.0} found as without the switch; {:.0} slots \
         known by their records' words (LARP_LIST_ONE_READ)",
        n[NOTHING],
        n[LISTS],
        n[ENTRIES],
        n[CONSTANTS],
        n[BYTES],
        n[NULLS],
        n[BEFORE],
        n[WORDS],
    );
    if checks() {
        let ways: [String; WAYS] = std::array::from_fn(|at| {
            format!("{:.0} {} ({:.3} different)", n[COMPARED + at], WAY_WORDS[at], n[DIFFERENT + at])
        });
        tracing::info!(
            target: "larp_gpu::host",
            "table lists compared with the path without the switches, per frame (different: to be 0): {} \
             (LARP_LIST_CHECK)",
            ways.join(", "),
        );
    }
}

// ----- What a bind reads of a stage's plan -----

/// What a bind reads of one table of a stage's plan (`TablePlan`), in one
/// place. The plan's vectors lie wherever they were made, a line of memory
/// each, seldom in the cache of the thread that binds.
pub(crate) struct Slim {
    /// `TablePlan::named_bits`, `TablePlan::slot_bits`.
    pub(super) named: [u64; 2],
    pub(super) slots: [u64; 2],
    /// One past the last entry the stage names.
    pub(super) reach: u32,
    pub(super) slot: u8,
    pub(super) every_slot: bool,
    /// It says all a bind needs: the stage names no entry past the bits, and
    /// selects none beside those it names. Otherwise the plan is read.
    pub(super) whole: bool,
}

impl Slim {
    pub(crate) fn of(plan: &TablePlan) -> Slim {
        let two = |bits: &[u64]| [0usize, 1].map(|at| bits.get(at).copied().unwrap_or(0));
        Slim {
            named: two(&plan.named_bits),
            slots: two(&plan.slot_bits),
            reach: plan.named.len() as u32,
            slot: plan.slot,
            every_slot: plan.every_slot,
            whole: plan.indexed.is_empty()
                && plan.halves.is_empty()
                && plan.half_dwords.is_empty()
                && plan.named.len() <= 128
                && plan.named_bits.len() <= 2
                && plan.slot_bits.len() <= 2,
        }
    }

    /// Whether it says of `plan` all that a bind reads there
    /// (`LARP_LIST_CHECK`): the table's root parameter, the entries the stage
    /// names (by their kinds and by their bits) and those it takes as slots
    /// alone, one past the last it names, and that there is nothing more to
    /// read.
    fn says(&self, plan: &TablePlan) -> bool {
        let mut named = [0u64; 2];
        for (k, _) in plan.named.iter().enumerate().filter(|(_, kind)| kind.is_some()) {
            let Some(word) = named.get_mut(k / 64) else { return false };
            *word |= 1 << (k % 64);
        }
        let same = |mine: &[u64; 2], bits: &[u64]| {
            bits.len() <= 2 && (0..2).all(|at| mine[at] == bits.get(at).copied().unwrap_or(0))
        };
        self.slot == plan.slot
            && self.reach as usize == plan.named.len()
            && self.every_slot == plan.every_slot
            && self.named == named
            && same(&self.named, &plan.named_bits)
            && same(&self.slots, &plan.slot_bits)
            && plan.indexed.is_empty()
            && plan.halves.is_empty()
            && plan.half_dwords.is_empty()
    }
}

// ----- Slots known by their records' words -----

/// The slots of the views kept by address, by the words of the records that
/// name them so and nothing else (`stage::by_words`), as the looks of one
/// draw state found them: ahead of a map under a lock, a place for a few,
/// where a later one takes the place of another. An answer stands while its
/// stamp does ([`Known::begin`]): the same live list, no staged slot moved
/// (`stage::moved`: no change met a kept view), and the frame the view was
/// used in (a view is let go as idle some frames after its last use), so it
/// is the slot the map would give.
#[derive(Default)]
struct Known {
    /// The live list's serial (never 0, so the first stamp is a new one),
    /// the count of staged slots moved, the frame.
    stamp: (u64, u64, u64),
    /// Which stamp the places written since are of (0: none).
    epoch: u32,
    places: Vec<KnownPlace>,
}

#[derive(Clone, Copy, Default)]
struct KnownPlace {
    key: u64,
    epoch: u32,
    /// The slot, with [`OF_TEXTURE`].
    slot: u32,
}

/// Places of a [`Known`].
const KNOWN_PLACES: usize = 256;
/// In a place's slot: the view is of a texture (`Quick::texture`).
const OF_TEXTURE: u32 = 1 << 31;

impl Known {
    fn begin(&mut self, stamp: (u64, u64, u64)) {
        if self.stamp == stamp {
            return;
        }
        self.stamp = stamp;
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            // (Come round: no place of an epoch long past answers again.)
            self.places.fill(KnownPlace::default());
            self.epoch = 1;
        }
    }

    fn place(key: u64) -> usize {
        (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as usize % KNOWN_PLACES
    }

    /// The slot noted for `key` under this stamp, and whether its view is of
    /// a texture.
    fn find(&self, key: u64) -> Option<(u32, bool)> {
        let at = self.places.get(Self::place(key))?;
        (at.epoch == self.epoch && at.key == key).then_some((at.slot & !OF_TEXTURE, at.slot & OF_TEXTURE != 0))
    }

    fn note(&mut self, key: u64, slot: u32, texture: bool) {
        if self.places.is_empty() {
            self.places.resize(KNOWN_PLACES, KnownPlace::default());
        }
        let slot = slot | if texture { OF_TEXTURE } else { 0 };
        self.places[Self::place(key)] = KnownPlace { key, epoch: self.epoch, slot };
    }
}

/// The words of record `r` that name its view.
fn key_of(r: &Record) -> u64 {
    u64::from(r.generation) << 32 | u64::from(r.i)
}

// ----- A build from one read -----

/// Where `size` bytes at title address `address` lie in the heap view of
/// `[start, end)`, in units of 16 bytes: what `HostHeap::heap_view` answers
/// once that view is made (`HostHeap::heap_view_span`).
#[inline]
fn units_in((start, end): (u64, u64), address: u64, size: u32) -> Option<u32> {
    (address >= start && address + u64::from(size) <= end && (address - start).is_multiple_of(16))
        .then(|| ((address - start) / 16) as u32)
}

/// Reads into `out` the records of the table at `table`, by its `entries`
/// (none for one at or past `in_heap`, the table's slots in the heap), and
/// asks the processor for the word each staged view will be found by. Not
/// for a record that is the one of the list before (`before`, by entry;
/// empty: none): its word is kept.
fn read_records(
    out: &mut Vec<Option<[u64; 4]>>,
    table: u64,
    in_heap: u32,
    entries: &[u32],
    before: &[Option<[u64; 4]>],
) {
    out.clear();
    out.extend(entries.iter().enumerate().map(|(i, e)| {
        let k = e & tablefill::INDEX;
        // SAFETY: an entry of the table in the view heap, 32 bytes.
        let record = (k < in_heap).then(|| unsafe { ((table + u64::from(k) * 32) as *const [u64; 4]).read_unaligned() });
        if let Some(raw) = &record
            && before.get(i).is_none_or(|was| *was != record)
            && let Names::Staged(r) = names_in(raw)
        {
            stage::ahead(&r);
        }
        record
    }));
}

/// What a draw state keeps for the builds of its tables' lists.
#[derive(Default)]
pub(super) struct Fill {
    /// `LARP_LIST_ONE_READ`, `LARP_LIST_CHECK`, from the first bind on.
    on: bool,
    checks: bool,
    /// The records of the table being built, by entry.
    records: Vec<Option<[u64; 4]>>,
    /// The title addresses the view heap's heap view shows (none: nothing is
    /// named by its place here), and whether this build has held the fed
    /// heap's copy for its list.
    span: Option<(u64, u64)>,
    held: bool,
    known: Known,
    /// Counts not told yet ([`COUNT`]), and the binds since they were.
    tally: [u32; COUNTS],
    binds: u32,
}

impl Fill {
    /// Before a stage's bind of its tables: the state is live with serial
    /// `live`, and `moved` is the count of staged slots moved its lists will
    /// stand under (`stage::moved`), read before any look.
    #[inline]
    pub(super) fn begin(&mut self, live: u64, moved: u64) {
        if !one_read() && !steady() {
            return;
        }
        (self.on, self.checks) = (alternate::now(Switch::ListOneRead), checks());
        self.known.begin((live, moved, crate::frame::current()));
        self.binds += 1;
        if self.binds >= TOLD {
            self.tell();
        }
    }

    /// Whether lists are built from one read of their tables.
    pub(super) fn on(&self) -> bool {
        self.on
    }

    /// Whether what the switches answer is compared (`LARP_LIST_CHECK`).
    #[inline]
    pub(super) fn checking(&self) -> bool {
        self.checks
    }

    /// Where a bind reads what it needs of `plan`, one table of its stage's
    /// plan: `slim`, if the stage has it (`LARP_LIST_ONE_READ`) and it says
    /// all there is to read; none: in the plan itself. With `LARP_LIST_CHECK`
    /// the two are compared and the plan itself is read.
    #[inline]
    pub(super) fn plan_of<'a>(&mut self, slim: Option<&'a Slim>, plan: &TablePlan) -> Option<&'a Slim> {
        let slim = slim.filter(|s| s.whole)?;
        if self.checks {
            self.compared(PLAN, slim.says(plan), || {
                format!(
                    "of the table at root parameter {}, entries {:x?} named, {:x?} in the plan",
                    plan.slot, slim.named, plan.named_bits
                )
            });
            return None;
        }
        Some(slim)
    }

    /// Tells the counts of binds not told yet, if any were made: the state's
    /// list is done.
    pub(super) fn flush(&mut self) {
        if self.binds > 0 {
            self.tell();
        }
    }

    /// The state starts over (`State::clear`): as before its first bind, but
    /// for the room it has. (The places of [`Known`] need no emptying: the
    /// next live list's stamp is another, its serial being never 0.)
    pub(super) fn clear(&mut self) {
        self.flush();
        (self.on, self.checks) = (false, false);
        self.records.clear();
        (self.span, self.held) = (None, false);
        self.known.stamp = (0, 0, 0);
    }

    /// Tells the state's counts ([`COUNT`]). The constants named here are
    /// counted with those of `constants_in_place` too, whose report is of
    /// all of them.
    fn tell(&mut self) {
        self.binds = 0;
        crate::host::CONSTANTS_IN_PLACE.fetch_add(u64::from(self.tally[CONSTANTS]), Relaxed);
        for (count, mine) in COUNT.iter().zip(&mut self.tally) {
            if *mine != 0 {
                count.fetch_add(u64::from(std::mem::take(mine)), Relaxed);
            }
        }
        if self.records.capacity() > RECORDS_KEPT {
            self.records = Vec::new();
        }
    }

    /// Reads the transient table at `table`, `in_heap` of whose slots lie in
    /// the heap, for the build of its list `built`, whose entries are laid
    /// out: every record once ([`read_records`]). `from_before`: `built`
    /// still has the records of the list before.
    pub(super) fn read_whole(&mut self, host: &HostHeap, table: u64, in_heap: u32, from_before: bool, built: &Built) {
        let before: &[Option<[u64; 4]>] = if from_before { &built.records } else { &[] };
        read_records(&mut self.records, table, in_heap, &built.entries, before);
        // (Diagnostics builds count and note constants and bytes where the
        // path without the switch names them: there only the check asks for
        // their places.)
        self.span = if cfg!(feature = "diagnostics") && !self.checks { None } else { host.heap_view_span() };
        self.held = false;
        self.tally[LISTS] += 1;
        self.tally[ENTRIES] += self.records.len() as u32;
    }

    /// The record read for entry `i` of the table being built, at `handle`.
    /// With `LARP_LIST_CHECK` it is read again at its entry's turn, as
    /// without the switch, whether the entry is then carried or found:
    /// compared, and the one used.
    #[inline]
    pub(super) fn record(&mut self, i: usize, handle: u64) -> Option<[u64; 4]> {
        if self.checks
            && let Some(then) = self.records[i]
        {
            let (now, _) = crate::descriptor::read_raw_and_staged(handle);
            self.compared(RECORD, now == then, || format!("entry {i} at {handle:#x}, {then:x?} then, {now:x?} now"));
            self.records[i] = Some(now);
        }
        self.records[i]
    }

    /// The build is done: its list has the records its words were found
    /// from.
    pub(super) fn records_to(&mut self, built: &mut Built) {
        std::mem::swap(&mut self.records, &mut built.records);
    }

    /// The word of an entry whose record names bytes of the fed heap by
    /// itself, constants or a buffer view's, with what it is counted as:
    /// their place in the heap view. The list's read of that heap is noted
    /// at the build's first: the note is of the heap's one copy, whatever
    /// the bytes (`crate::shadow::Shadow::owned_use`), and bytes in the heap
    /// view are bytes of that copy. None: found as without the switch.
    #[inline]
    fn word_in_place(&mut self, list: &HostList, names: &Names) -> Option<(usize, u32)> {
        let span = self.span?;
        let (what, flag, who, address, size) = match names {
            Names::Constant(address, size) => {
                (CONSTANTS, larp_shader::emit::CONSTANTS_IN_HEAP, Who::TableCbv, *address, *size)
            }
            Names::Staged(r) => {
                let (address, size) = stage::carried_bytes(r)?;
                (BYTES, larp_shader::emit::BYTES_IN_HEAP, Who::TableSrv, address, size)
            }
            Names::Nothing => return None,
        };
        let units = units_in(span, address, size)?;
        if !self.held {
            let copy = crate::heapfeed::copy_holding(address, u64::from(size)).filter(|copy| copy.fed())?;
            copy.refresh(list, address, u64::from(size), Ask::sized(who, u64::from(size)));
            self.held = true;
        }
        Some((what, flag | units))
    }

    /// The slot remembered for record `r`, in the form of `stage::quick`.
    #[inline]
    fn remembered(&self, r: &Record) -> Option<Quick> {
        if !self.on || !stage::by_words(r) {
            return None;
        }
        let (index, texture) = self.known.find(key_of(r))?;
        Some(Quick { index, texture, carried: false, nothing: false })
    }

    /// Remembers the view `taken` that `stage::take` found for record `r`,
    /// if it was by the record's words, among the views kept by address;
    /// `texture`: it is of a texture.
    #[inline]
    pub(super) fn remember(&mut self, r: &Record, taken: &stage::Taken, texture: bool) {
        if self.on && taken.by_address() && stage::by_words(r) {
            self.known.note(key_of(r), taken.index(), texture);
        }
    }

    /// `LARP_LIST_CHECK`: an answer had in way `way` was compared with the
    /// one of the path without the switches. Counted; the first differences
    /// are said, in the words of `said`.
    fn compared(&mut self, way: usize, same: bool, said: impl FnOnce() -> String) {
        self.tally[COMPARED + way] += 1;
        if same {
            return;
        }
        self.tally[DIFFERENT + way] += 1;
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Relaxed) < 16 {
            let what = said();
            tracing::warn!(
                target: "larp_gpu::host",
                "LARP_LIST_CHECK: {} differ: {what} (the first 16 are said)",
                WAY_WORDS[way]
            );
        }
    }
}

/// An entry whose word is a place: of constants, of a view's bytes, or the
/// slot that reads zeros for a null constant view.
fn placed(word: u32) -> Entry {
    Entry { word, owed: false, lasts: Lasts::List, own: Own::Place }
}

impl State {
    /// The staged slot record `r` gives with one load (`stage::quick`), or,
    /// where it names its view by its words alone, as this state found it
    /// before ([`Known`]). What `LARP_LIST_STEADY` and [`Known`] say of an
    /// entry (`kind`: its class in the layout) enters a bind here and
    /// nowhere else, so with `LARP_LIST_CHECK` it is compared here, and the
    /// bind goes on as without them.
    #[inline]
    pub(super) fn slot_of(&mut self, list: &HostList, r: &Record, kind: ResourceType) -> Option<Quick> {
        let found = match stage::quick(r) {
            Some(q) if !q.nothing => return Some(q),
            Some(q) => q,
            None => self.fill.remembered(r)?,
        };
        if self.fill.checks {
            return self.slot_checked(list, r, kind, found);
        }
        self.fill.tally[if found.nothing { NOTHING } else { WORDS }] += 1;
        Some(found)
    }

    /// `LARP_LIST_CHECK`, at the slot `found` [`State::slot_of`] has for
    /// record `r`: the view found on the path without the switches is at that
    /// slot, and is of a texture where it is said to be; and where a use of
    /// it is said to owe nothing, `readable` does nothing for it: it gives no
    /// steady answer, and the list's textures are used as before. What that
    /// path is to go on with is returned: for a slot remembered, none (what a
    /// later read at it answers is compared by [`State::read_checked`]). (A
    /// change another thread tells between the two looks shows as a
    /// difference; the list is taken again at its next bind either way.)
    #[cold]
    fn slot_checked(&mut self, list: &HostList, r: &Record, kind: ResourceType, found: Quick) -> Option<Quick> {
        let taken = stage::find(r, &self.live);
        let same = taken.as_ref().is_some_and(|taken| {
            let texture = crate::descriptor::host::is_texture_view(taken.view());
            if (taken.index(), texture) != (found.index, found.texture) {
                return false;
            }
            if !found.nothing {
                return taken.by_address();
            }
            let uses = list.uses_key();
            taken.owes_nothing()
                && readable(list, kind, taken.view(), Some(taken)).is_none()
                && list.uses_key() == uses
        });
        let at = taken.map(|taken| taken.index());
        let way = if found.nothing { OWES } else { KNOWN };
        self.fill.compared(way, same, || {
            format!("record {:#x} {:#x} at slot {:#x}, a look now finds {at:x?}", r.i, r.generation, found.index)
        });
        found.nothing.then_some(Quick { nothing: false, ..found })
    }

    /// `LARP_LIST_CHECK`, at an entry whose record `r` named no slot that
    /// [`State::read_entry`] could go by, so that it asks `found`, the path
    /// without the switches. Where the state remembers a slot for the record
    /// ([`Known`]), the read at that slot ([`State::read_slot`]) is made
    /// first: that path then has the same answer, and moves none of the
    /// list's textures to another use. Its answer is returned. (The view is
    /// made readable twice, as by two uses of it in the list.)
    #[cold]
    pub(super) fn read_checked(
        &mut self,
        list: &HostList,
        r: &Record,
        word: u32,
        kind: ResourceType,
        found: impl FnOnce() -> Option<Lasts>,
    ) -> Option<Lasts> {
        let known = match self.fill.remembered(r) {
            Some(q) => self.read_slot(list, r, q, word, kind),
            None => None,
        };
        let uses = list.uses_key();
        let lasts = found();
        if let Some(known) = known {
            let same = known == lasts && list.uses_key() == uses;
            self.fill.compared(READ, same, || {
                let [at_slot, by_record] = [known, lasts].map(|lasts| lasts.map(|lasts| lasts as u32));
                format!(
                    "record {:#x} {:#x} at slot {word:#x}, lasting {at_slot:?} there, {by_record:?} by the record",
                    r.i, r.generation
                )
            });
        }
        lasts
    }

    /// [`State::stand`]'s entry for a record of a table read once
    /// ([`Fill::read_whole`]): `raw`, of descriptor `title` of the view heap,
    /// at `handle`, slot `slot` of its table. As [`State::list_entry`] finds
    /// it, with no more reads of the record; `kind`, `read` and `kept` as
    /// there. A slot named by its bytes' place is added to `bytes`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn entry_read_once(
        &mut self,
        list: &HostList,
        host: &HostHeap,
        (heap_key, staged_here): (usize, bool),
        (title, handle, slot): (u32, u64, TableSlot),
        raw: &[u64; 4],
        kind: ResourceType,
        read: bool,
        kept: Option<(Own, u32)>,
        bytes: &mut Vec<TableSlot>,
    ) -> Option<Entry> {
        let names = names_in(raw);
        let place = match &names {
            // (The null constant view reads zeros. Counted as such in
            // diagnostics builds, on the path without the switch.)
            Names::Constant(address, size) if *address == 0 || *size == 0 => {
                if cfg!(feature = "diagnostics") && !self.fill.checks {
                    None
                } else {
                    Some((NULLS, self.null_constants(heap_key, host)?))
                }
            }
            names => self.fill.word_in_place(list, names),
        };
        let at = (title, handle, slot);
        if self.fill.checks {
            // As without the switch, from the record as it is now (`raw` is
            // too, [`Fill::record`]).
            let (_, staged) = crate::descriptor::read_raw_and_staged(handle);
            let heap_in = (heap_key, staged_here);
            let entry = self.entry_before(list, host, heap_in, at, staged, kind, read, kept, false, bytes)?;
            if let Some((_, word)) = place {
                let same =
                    entry.word == word && entry.own == Own::Place && entry.lasts == Lasts::List && !entry.owed;
                self.fill.compared(PLACE, same, || {
                    format!("slot {slot} at {handle:#x}, {word:#x}, and {:#x} (own {})", entry.word, entry.own as u32)
                });
            }
            return Some(entry);
        }
        if let Some((what, word)) = place {
            self.fill.tally[what] += 1;
            if what == BYTES {
                bytes.push(slot);
            }
            return Some(placed(word));
        }
        let staged = match names {
            Names::Staged(r) => Some(r),
            Names::Constant(..) | Names::Nothing => None,
        };
        if staged_here
            && let Some(r) = &staged
            && let Some(entry) = self.named_entry(list, r, kind, read)
        {
            return Some(entry);
        }
        self.fill.tally[BEFORE] += 1;
        self.entry_before(list, host, (heap_key, staged_here), at, staged, kind, read, kept, true, bytes)
    }

    /// The entry of a build as [`State::stand`] finds it without the switch,
    /// `staged` being the staged record at `handle`; `looked`: its look with
    /// one load was made, and did not do.
    #[allow(clippy::too_many_arguments)]
    fn entry_before(
        &mut self,
        list: &HostList,
        host: &HostHeap,
        (heap_key, staged_here): (usize, bool),
        (title, handle, slot): (u32, u64, TableSlot),
        staged: Option<Record>,
        kind: ResourceType,
        read: bool,
        kept: Option<(Own, u32)>,
        looked: bool,
        bytes: &mut Vec<TableSlot>,
    ) -> Option<Entry> {
        if let Some(word) = staged.as_ref().and_then(|r| bytes_word_of(list, host, r)) {
            bytes.push(slot);
            return Some(placed(word));
        }
        self.list_entry_with(list, Some(title), host, heap_key, staged_here, handle, staged, kind, read, kept, looked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table's records are read in its entries' order, none past the
    /// heap's end, whatever the room had before; the list before only says
    /// what is not asked for ahead.
    #[test]
    fn a_tables_records_are_read_once_in_its_entries_order() {
        let slots: Vec<[u64; 4]> = (0..8u64).map(|k| [k << 8, k, k + 1, k + 2]).collect();
        let table = slots.as_ptr() as u64;
        let entries: Vec<u32> = [5u32, 0, 7, 2].iter().map(|k| k | tablefill::CBV << tablefill::CLASS_SHIFT).collect();
        let mut records = vec![None; 9];
        read_records(&mut records, table, 7, &entries, &[]);
        assert_eq!(records, [Some(slots[5]), Some(slots[0]), None, Some(slots[2])]);
        let mut again = Vec::new();
        read_records(&mut again, table, 7, &entries, &records);
        assert_eq!(again, records);
        read_records(&mut again, table, 0, &entries, &records);
        assert_eq!(again, [None; 4]);
    }

    /// Bytes have a place exactly where `HostHeap::heap_view` gives one, and
    /// the same.
    #[test]
    fn a_place_is_the_heap_views() {
        let (start, end) = (0x1_0000_0000u64, 0x1_0000_1000u64);
        for address in (start - 0x40..end + 0x40).step_by(4) {
            for size in [1u32, 4, 16, 100, 256, 0x1000] {
                let inside = start <= address && address + u64::from(size) <= end;
                let place = (inside && (address - start).is_multiple_of(16)).then(|| ((address - start) >> 4) as u32);
                assert_eq!(units_in((start, end), address, size), place, "{address:#x}+{size}");
            }
        }
        assert_eq!(units_in((start, end), start, 0x1000), Some(0));
        assert_eq!(units_in((start, end), start + 0x30, 16), Some(3));
        assert_eq!(units_in((start, end), start + 0x38, 16), None);
        assert_eq!(units_in((start, end), start, 0x1001), None);
    }

    /// A slot remembered answers for its record's words alone, under the
    /// stamp it was found at alone: another live list, a staged slot moved
    /// and another frame each make it unknown.
    #[test]
    fn a_slot_is_known_under_its_stamp_alone() {
        let mut known = Known::default();
        assert_eq!(known.find(7), None);
        known.begin((1, 10, 100));
        assert_eq!(known.find(0), None, "nothing noted, no place answers");
        known.note(7, 0x55, false);
        known.note(8, 0x66, true);
        for _ in 0..2 {
            assert_eq!((known.find(7), known.find(8)), (Some((0x55, false)), Some((0x66, true))));
            assert_eq!(known.find(9), None);
            known.begin((1, 10, 100));
        }
        for stamp in [(2, 10, 100), (2, 11, 100), (2, 11, 101)] {
            known.begin(stamp);
            assert_eq!((known.find(7), known.find(8)), (None, None), "{stamp:?}");
            known.note(7, 0x77, false);
            assert_eq!(known.find(7), Some((0x77, false)));
        }
        // Two that share a place: the later one has it.
        let place = Known::place(7);
        let other = (100u64..).find(|&k| Known::place(k) == place).expect("256 places");
        known.note(other, 0x88, false);
        assert_eq!((known.find(7), known.find(other)), (None, Some((0x88, false))));
    }

    #[test]
    fn a_count_of_stamps_come_round_forgets_everything() {
        let mut known = Known::default();
        known.begin((1, 0, 0));
        known.note(7, 1, false);
        known.epoch = u32::MAX;
        known.note(8, 2, false);
        known.begin((2, 0, 0));
        assert_eq!(known.epoch, 1);
        assert_eq!((known.find(7), known.find(8)), (None, None));
    }

    /// A table's plan that names the entries `named` and takes `slots` as
    /// slots alone.
    fn plan(named: &[usize], slots: &[usize], every_slot: bool) -> TablePlan {
        let mut kinds = vec![None; named.iter().max().map_or(0, |k| k + 1)];
        for &k in named {
            kinds[k] = Some(ResourceType::Srv);
        }
        let bits = |of: &[usize]| {
            let mut bits = vec![0u64; of.iter().max().map_or(0, |k| k / 64 + 1)];
            for k in of {
                bits[k / 64] |= 1 << (k % 64);
            }
            bits
        };
        TablePlan {
            slot: 5,
            used: Vec::new(),
            named: kinds,
            named_bits: bits(named),
            indexed: Vec::new(),
            halves: Vec::new(),
            half_dwords: Vec::new(),
            slot_bits: bits(slots),
            every_slot,
            #[cfg(feature = "diagnostics")]
            constant_reads: Vec::new(),
        }
    }

    /// What a bind reads of a table's plan is the same from its slim form.
    #[test]
    fn a_slim_plan_says_what_the_plan_does() {
        let cases: [(&[usize], &[usize], bool); 4] =
            [(&[0, 3, 63, 64, 100], &[1, 64], false), (&[], &[], true), (&[127], &[127], false), (&[2], &[], false)];
        for (named, slots, every_slot) in cases {
            let full = plan(named, slots, every_slot);
            let slim = Slim::of(&full);
            assert!(slim.whole);
            assert_eq!((slim.slot, slim.every_slot, slim.reach), (5, every_slot, full.named.len() as u32));
            let of_plan = Reads { named: &full.named, bits: &full.named_bits, picks: &[] };
            let of_slim = Reads { named: &[], bits: &slim.named, picks: &[] };
            for k in 0..200u32 {
                assert_eq!((of_slim.names(k), of_slim.has(k)), (of_plan.names(k), of_plan.has(k)), "entry {k}");
                assert_eq!(of_slim.names(k), named.contains(&(k as usize)), "entry {k}");
                let bit = |bits: &[u64]| bits.get(k as usize / 64).is_some_and(|w| w & 1 << (k % 64) != 0);
                assert_eq!(bit(&slim.slots), bit(&full.slot_bits), "entry {k}");
            }
        }
    }

    /// A table a stage selects entries of by a root constant, moves halves
    /// through or names past the bits is read from the plan itself.
    #[test]
    fn a_table_with_more_to_read_is_left_to_the_plan() {
        assert!(!Slim::of(&plan(&[128], &[], false)).whole);
        assert!(!Slim::of(&plan(&[1], &[128], false)).whole);
        let mut halves = plan(&[1], &[], false);
        halves.halves.push(1);
        assert!(!Slim::of(&halves).whole);
        let mut dwords = plan(&[1], &[], false);
        dwords.half_dwords.push(8);
        assert!(!Slim::of(&dwords).whole);
        let mut picked = plan(&[1], &[], false);
        picked.indexed.push(larp_shader::resource::RootIndexedView {
            table_slot: 5,
            constant_slot: 0,
            constant_dword: 0,
            byte_offset: 0,
            shift: 0,
        });
        assert!(!Slim::of(&picked).whole);
    }

    /// A slim plan says its own plan and no other: with any one part of what
    /// a bind reads changed, the two differ.
    #[test]
    fn a_slim_plan_says_no_other_plan() {
        let (named, slots) = ([0usize, 3, 64], [3usize]);
        let ours = || plan(&named, &slots, false);
        let slim = Slim::of(&ours());
        assert!(slim.says(&ours()));
        let others: [(&[usize], &[usize], bool); 8] = [
            (&[0, 3, 65], &[3], false),
            (&[0, 64], &[3], false),
            (&[0, 3, 64, 70], &[3], false),
            (&[0, 3], &[3], false),
            (&[0, 3, 64, 128], &[3], false),
            (&[0, 3, 64], &[4], false),
            (&[0, 3, 64], &[3, 64], false),
            (&[0, 3, 64], &[3], true),
        ];
        for (named, slots, every_slot) in others {
            assert!(!slim.says(&plan(named, slots, every_slot)), "{named:?} {slots:?} {every_slot}");
        }
        // The parts that go together in a plan, each changed alone.
        let changed = |change: fn(&mut TablePlan)| {
            let mut other = ours();
            change(&mut other);
            other
        };
        let parts: [fn(&mut TablePlan); 6] = [
            |p| p.slot = 6,
            |p| p.named.push(None),
            |p| p.named_bits[0] |= 1 << 5,
            |p| p.slot_bits.push(1),
            |p| p.halves.push(1),
            |p| p.half_dwords.push(8),
        ];
        for (at, change) in parts.into_iter().enumerate() {
            assert!(!slim.says(&changed(change)), "part {at}");
        }
        // (Of no entry, and up to the last entry its bits hold.)
        let ends: [(&[usize], &[usize], bool); 2] = [(&[], &[], true), (&[127], &[127], false)];
        for (named, slots, every_slot) in ends {
            let own = plan(named, slots, every_slot);
            assert!(Slim::of(&own).says(&own), "{named:?}");
        }
    }

    /// A bind reads a table's slim plan where it says all there is; with
    /// `LARP_LIST_CHECK` the plan itself, the two compared.
    #[test]
    fn a_checked_bind_reads_the_plan_itself() {
        let (ours, more, other) = (plan(&[1, 3], &[], false), plan(&[128], &[], false), plan(&[1], &[], false));
        let (slim, short) = (Slim::of(&ours), Slim::of(&more));
        let mut fill = Fill::default();
        assert!(fill.plan_of(None, &ours).is_none());
        assert!(fill.plan_of(Some(&short), &more).is_none());
        assert!(fill.plan_of(Some(&slim), &ours).is_some_and(|s| std::ptr::eq(s, &slim)));
        assert_eq!(fill.tally, [0; COUNTS]);
        fill.checks = true;
        assert!(fill.plan_of(None, &ours).is_none() && fill.plan_of(Some(&short), &more).is_none());
        assert_eq!(fill.tally, [0; COUNTS], "the plan itself is read, nothing to compare");
        assert!(fill.plan_of(Some(&slim), &ours).is_none());
        assert_eq!((fill.tally[COMPARED + PLAN], fill.tally[DIFFERENT + PLAN]), (1, 0));
        assert!(fill.plan_of(Some(&slim), &other).is_none());
        assert_eq!((fill.tally[COMPARED + PLAN], fill.tally[DIFFERENT + PLAN]), (2, 1));
    }

    /// With `LARP_LIST_CHECK` a record is the one its slot has at its entry's
    /// turn, as without the switch, and one written since the table was read
    /// is counted as different. Without it, it is the one read then.
    #[test]
    fn a_checked_record_is_read_again_at_its_turn() {
        let mut slots: Vec<[u64; 4]> = (0..3u64).map(|k| [k << 8, k, k + 1, k + 2]).collect();
        let table = slots.as_mut_ptr() as u64;
        let mut fill = Fill { checks: true, ..Fill::default() };
        read_records(&mut fill.records, table, 3, &[0, 2, 7], &[]);
        assert_eq!(fill.record(0, table), Some(slots[0]));
        assert_eq!(fill.record(2, table + 7 * 32), None, "past the heap's end: not read");
        slots[2] = [9; 4];
        assert_eq!(fill.record(1, table + 2 * 32), Some([9; 4]));
        assert_eq!((fill.tally[COMPARED + RECORD], fill.tally[DIFFERENT + RECORD]), (2, 1));
        assert_eq!(fill.records, [Some(slots[0]), Some([9; 4]), None], "what the list keeps");
        fill.checks = false;
        slots[2] = [8; 4];
        assert_eq!(fill.record(1, table + 2 * 32), Some([9; 4]));
        assert_eq!(fill.tally[COMPARED + RECORD], 2);
    }

    /// A state's counts are told once, and a difference is counted beside
    /// what was compared.
    #[test]
    fn a_states_counts_are_told_once() {
        let mut fill = Fill::default();
        fill.compared(KNOWN, true, || unreachable!("nothing to say of the same answer"));
        fill.compared(KNOWN, false, || "a test".to_owned());
        let told = || [COMPARED + KNOWN, DIFFERENT + KNOWN].map(|at| COUNT[at].load(Relaxed));
        let before = told();
        fill.tell();
        fill.tell();
        assert_eq!(told(), [before[0] + 2, before[1] + 1]);
        assert_eq!(fill.tally, [0; COUNTS]);
    }

    /// A state that starts over has told what it counted and answers nothing
    /// of the list before, were the next one's numbers the same.
    #[test]
    fn a_state_that_starts_over_keeps_no_answer() {
        let mut fill = Fill { on: true, checks: true, held: true, binds: 3, ..Fill::default() };
        fill.span = Some((0x1000, 0x2000));
        fill.records.push(None);
        fill.known.begin((4, 1, 1));
        fill.known.note(7, 0x55, false);
        fill.tally[DIFFERENT + PLACE] = 2;
        let told = || COUNT[DIFFERENT + PLACE].load(Relaxed);
        let before = told();
        fill.clear();
        assert_eq!(told(), before + 2);
        assert_eq!((fill.binds, fill.tally), (0, [0; COUNTS]));
        assert!(!fill.on() && !fill.checks && !fill.held && fill.span.is_none() && fill.records.is_empty());
        fill.known.begin((4, 1, 1));
        assert_eq!(fill.known.find(7), None);
        fill.clear();
        assert_eq!(told(), before + 2, "nothing counted, nothing told");
    }
}
