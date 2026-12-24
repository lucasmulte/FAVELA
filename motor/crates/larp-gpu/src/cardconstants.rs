//! Where a list's copies of constants on the card lie
//! (`crate::host::HostList::card_constants`: bytes a constant buffer view cannot be bound to where
//! they are, in memory the card writes), and with `LARP_CARD_CONSTANTS_KEPT` which of them a later
//! draw takes again in place of another copy.
//!
//! Such a copy is three barrier calls and a copy between two draws, and it ends an open render
//! pass. Made again at every bind, a view hundreds of draws of one pass read costs that hundreds of
//! times, with the same bytes each time. What stands between two binds is what counts: a shader's
//! write is seen by a later draw only behind a barrier, and every other work on the card that
//! writes a buffer is a command of its own. So a copy is taken again by the draws and dispatches
//! that follow it, until the list records anything else ([`Copies::clear`]) or binds the bytes to
//! a shader that may write them ([`Copies::wrote`], which no barrier has to announce).

use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;

use crate::host::FastMap;

/// The bytes of one buffer of such copies.
pub(crate) const SIZE: u64 = 1 << 20;

/// The buffers a list may fill. One was all it had: past it the bytes were filled from title
/// memory at submission, which does not hold what the card wrote. That is left for a list past
/// these.
pub(crate) const MOST: usize = 8;

/// Since the last frame-rate line: the copies made, those a later draw took again, and the
/// buffers made past a list's first.
pub(crate) static CARD_COPIES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
pub(crate) const MADE: usize = 0;
pub(crate) const AGAIN: usize = 1;
pub(crate) const FURTHER: usize = 2;

/// `LARP_CARD_CONSTANTS_KEPT=1` (off by default; FAVELA 23/12, not measured): a copy of constants
/// made on the card is taken again by the draws after it that ask for the same bytes, while the
/// list records nothing but draws and dispatches and none of them is bound to write the bytes.
pub(crate) fn kept() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_KEPT.with(std::cell::Cell::get) {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_CARD_CONSTANTS_KEPT");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "copies of constants on the card are kept over the draws that follow them (LARP_CARD_CONSTANTS_KEPT)"
            );
        }
        on
    })
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`kept`] whatever the environment says.
    pub(crate) static TEST_KEPT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether the copies made for the tables' own constant views are theirs alone: `LARP_READ_CHECK`
/// compares a promoted view with its table's, and where both were bound from one kept copy, or
/// from two kept by one rule, a copy too old would give the same answer both ways. So the table's
/// is made at every bind, from what the card holds there, and never kept.
pub(crate) fn tables_own() -> bool {
    larp_shader::emit::read_check()
}

/// How many buffers of copies a list may fill: [`MOST`] with [`kept`], with [`tables_own`] (more
/// copies) or where shader resource views are bound as constant views
/// (`LARP_PROMOTE_TABLE_SRV_CB`), which adds copies of memory the card writes; else one.
pub(crate) fn most() -> usize {
    if kept() || tables_own() || larp_shader::emit::promote_table_srv() { MOST } else { 1 }
}

/// Where the next copy goes: the buffer being filled, and the bytes used of it.
#[derive(Debug, Default)]
pub(crate) struct Room {
    buffer: usize,
    used: u64,
}

impl Room {
    /// Room for `bytes` bytes (a multiple of 256): the buffer's number, of `most`, and the byte in
    /// it. A buffer without the room is left as it is for the next one.
    pub(crate) fn take(&mut self, bytes: u64, most: usize) -> Option<(usize, u64)> {
        if bytes > SIZE {
            return None;
        }
        if self.used + bytes > SIZE {
            if self.buffer + 1 >= most {
                return None;
            }
            (self.buffer, self.used) = (self.buffer + 1, 0);
        }
        let at = self.used;
        self.used += bytes;
        Some((self.buffer, at))
    }
}

/// What a copy was made from: the card buffer (its address as an object), the byte in it, the
/// bytes, and the zeros put after them.
pub(crate) type From = (usize, u64, u64, u64);

/// The copies that still stand ([`kept`]).
#[derive(Debug, Default)]
pub(crate) struct Copies {
    /// By what they were made from: the buffer's number, the byte in it, and the title addresses.
    made: FastMap<From, (usize, u64, (usize, usize))>,
    /// From the lowest title address of one to the highest.
    span: (usize, usize),
}

impl Copies {
    /// The copy made from `from`, as [`Room::take`] placed it.
    pub(crate) fn find(&self, from: From) -> Option<(usize, u64)> {
        self.made.get(&from).map(|&(buffer, at, _)| (buffer, at))
    }

    /// A copy of title bytes `title` was made from `from` at `place`.
    pub(crate) fn made(&mut self, from: From, place: (usize, u64), title: (usize, usize)) {
        self.span = if self.made.is_empty() {
            title
        } else {
            (self.span.0.min(title.0), self.span.1.max(title.1))
        };
        self.made.insert(from, (place.0, place.1, title));
    }

    /// A shader bound from here on may write the title bytes `[from, to)`: the copies of any of
    /// them are let go. (The draw that binds it may read its copy: it was bound before.)
    pub(crate) fn wrote(&mut self, from: usize, to: usize) {
        if from < self.span.1 && self.span.0 < to {
            self.made.retain(|_, &mut (_, _, title)| !(from < title.1 && title.0 < to));
        }
    }

    /// The list records something else than a draw or a dispatch.
    pub(crate) fn clear(&mut self) {
        self.made.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.made.is_empty()
    }
}

/// With the promoted shader resource views, [`kept`] or [`tables_own`] on, for the frame-rate
/// line: the copies of constants made on the card in a frame. The first number to look at where
/// those switches cost the card time; and with the check alone, whether a list of the title's
/// fills more than the one buffer it has without them.
pub(crate) fn line(frames: f64) {
    use std::sync::atomic::Ordering;
    if !kept() && !tables_own() && !larp_shader::emit::promote_table_srv() {
        return;
    }
    let n: Vec<f64> = CARD_COPIES.iter().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    tracing::info!(
        target: "larp_gpu::host",
        kept = kept(),
        "copies of constants on the card (a copy and three barrier calls between two draws each): {:.1} made a frame, \
         {:.1} taken again by a later draw, {:.2} buffers past a list's first (LARP_CARD_CONSTANTS_KEPT, \
         LARP_PROMOTE_TABLE_SRV_CB)",
        n[MADE],
        n[AGAIN],
        n[FURTHER],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One buffer, as without the switches: full, it takes no more; and a copy that would not fit
    /// an empty buffer is refused without a change.
    #[test]
    fn one_buffer_is_filled_once() {
        let mut r = Room::default();
        assert_eq!(r.take(256, 1), Some((0, 0)));
        assert_eq!(r.take(512, 1), Some((0, 256)));
        assert_eq!(r.take(SIZE, 1), None);
        assert_eq!(r.take(SIZE + 256, MOST), None);
        assert_eq!(r.take(SIZE - 768, 1), Some((0, 768)));
        assert_eq!(r.take(256, 1), None);
    }

    /// With more, the next begins where one has no room left, and the last is the end.
    #[test]
    fn further_buffers_are_filled_in_turn() {
        let mut r = Room::default();
        assert_eq!(r.take(SIZE - 256, 2), Some((0, 0)));
        assert_eq!(r.take(512, 2), Some((1, 0)));
        assert_eq!(r.take(SIZE - 512, 2), Some((1, 512)));
        assert_eq!(r.take(256, 2), None);
        assert_eq!(r.take(256, 3), Some((2, 0)));
    }

    /// A copy stands for the same bytes with the same zeros behind them, and for no others.
    #[test]
    fn a_copy_is_found_by_what_it_was_made_from() {
        let mut c = Copies::default();
        assert!(c.is_empty());
        c.made((1, 64, 32, 0), (0, 256), (1064, 1096));
        assert_eq!(c.find((1, 64, 32, 0)), Some((0, 256)));
        for other in [(2, 64, 32, 0), (1, 60, 32, 0), (1, 64, 36, 0), (1, 64, 32, 224)] {
            assert_eq!(c.find(other), None, "{other:?}");
        }
        c.clear();
        assert!(c.is_empty());
        assert_eq!(c.find((1, 64, 32, 0)), None);
    }

    /// A shader that may write some of a copy's bytes ends that copy and no other: up to its first
    /// byte and from its last on nothing of it is written.
    #[test]
    fn a_write_ends_the_copies_of_its_bytes() {
        let made = || {
            let mut c = Copies::default();
            c.made((1, 0, 32, 0), (0, 0), (1000, 1032));
            c.made((1, 100, 32, 0), (0, 256), (1100, 1132));
            c
        };
        let left = |from, to| {
            let mut c = made();
            c.wrote(from, to);
            (c.find((1, 0, 32, 0)).is_some(), c.find((1, 100, 32, 0)).is_some())
        };
        assert_eq!(left(900, 1000), (true, true));
        assert_eq!(left(1032, 1100), (true, true));
        assert_eq!(left(1132, 5000), (true, true));
        assert_eq!(left(1031, 1033), (false, true));
        assert_eq!(left(0, 1001), (false, true));
        assert_eq!(left(1131, 1132), (true, false));
        assert_eq!(left(0, usize::MAX), (false, false));
        assert_eq!(left(1000, 1000), (true, true));
    }

    /// A host list (never submitted): the draws after a copy take it again, until a shader is
    /// bound to write its bytes or the list records other work; then it is made anew. A copy of a
    /// table's own ([`tables_own`]) is another one, and leaves the kept one standing.
    #[test]
    fn a_list_copies_anew_after_what_may_change_the_bytes() {
        let Some(host) = crate::host::host() else {
            eprintln!("no host GPU; skipped");
            return;
        };
        let list = host.new_list().expect("a host list");
        let bytes = host.uav_buffer(crate::hostmem::Pool::Bind, 4096).expect("a card buffer");
        // 32 bytes at 64 of the buffer, of title memory from `title` on.
        let title = 0x10_0040_usize;
        let ask = |shared: bool| {
            let (_, at) = list.card_copy(0, (&bytes, 64), title as u64, 32, 32, shared).expect("room for a copy");
            at
        };
        TEST_KEPT.set(Some(true));
        let first = ask(true);
        assert_eq!(ask(true), first, "the next draw");
        let own = ask(false);
        assert_ne!(own, first, "a copy of the table's own");
        assert_eq!(ask(true), first, "the kept one stands beside it");
        list.card_wrote(title + 32, 64);
        assert_eq!(ask(true), first, "a write from its end on");
        list.card_wrote(title + 28, 4);
        let second = ask(true);
        assert!(second != first && second != own, "a write of its last dword");
        assert_eq!(ask(true), second);
        list.other_work();
        let third = ask(true);
        assert!(third != first && third != own && third != second, "other work");
        TEST_KEPT.set(Some(false));
        assert_ne!(ask(true), third, "without the switch each bind has its own");
        TEST_KEPT.set(None);
        list.close();
        list.release();
    }

    /// The span the copies cover begins anew once they were let go.
    #[test]
    fn the_span_follows_the_copies() {
        let mut c = Copies::default();
        c.made((1, 0, 32, 0), (0, 0), (1000, 1032));
        c.clear();
        c.made((1, 0, 32, 0), (0, 256), (5000, 5032));
        assert_eq!(c.span, (5000, 5032));
        c.wrote(1000, 1032);
        assert_eq!(c.find((1, 0, 32, 0)), Some((0, 256)));
        c.wrote(5031, 5032);
        assert!(c.is_empty());
    }
}
