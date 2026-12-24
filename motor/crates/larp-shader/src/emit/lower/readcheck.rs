//! `LARP_READ_CHECK`: what the promoted views give, checked on the card against what their tables'
//! views give.
//!
//! A table's view with a root constant view of its own ([`Lower::promoted_for`]) is read through
//! another cache, from bytes the host may have copied, behind the barriers of constant buffers.
//! With the switch each such read is made both ways: the program goes on with what the constant
//! view gave, and both answers go to a buffer every view heap shows at one slot
//! (`super::super::shader::loop_report_slot`: the loop report's, so the two are not on at once),
//! which the host reads (`crate::readcheck` in larp-gpu). A read is stored whether the answers are
//! the same or not, in two halves of the buffer: silence then says that no such read ran, and not
//! that all is well.
//!
//! For finding a fault, never for a measurement: every checked read costs what it was promoted to
//! save and a store besides, and a pixel program that stores is not cut early by depth.

use std::sync::atomic::{AtomicU64, Ordering};

use super::super::bitcode::{Attr, Bin, V, pred};
use super::{Lower, Source, Why};
use crate::resource::Site;

/// Entries of the check's buffer, a power of two: the first half for reads whose two answers were
/// the same, the second for those that differ.
pub const READ_CHECK_ENTRIES: u32 = 1 << 15;
/// The dwords of an entry ([`read_check_read`]).
pub const READ_CHECK_DWORDS: u32 = 8;
/// What tells an entry's last dword from bytes that are none.
const MARK: u32 = 0x5243_4b31;
/// In an entry's third dword: the view is a shader resource view.
const SRV: u32 = 1 << 23;
/// The reads checked of one program at most: each is the loads of both ways and two stores.
const MOST: u32 = 64;

/// The promoted reads translated with the check, and those left out of it past [`MOST`] of their
/// program (each lowering of a program counts its own).
static SITES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// See [`SITES`], for the host's line.
pub fn read_check_sites() -> [u64; 2] {
    [0, 1].map(|k: usize| SITES[k].load(Ordering::Relaxed))
}

/// `LARP_READ_CHECK=1` (off by default; FAVELA 23/12): the module's check. Not with
/// `LARP_LOOP_REPORT`, whose slot it takes. One of [`crate::SWITCHES`], so the shader cache keys
/// on it.
pub fn read_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        super::switch_on(std::env::var("LARP_READ_CHECK").ok().as_deref()) && !super::super::loop_report()
    })
}

thread_local! {
    /// For tests on this thread: [`read_check`] whatever the environment says.
    pub(in crate::emit) static TEST_READ_CHECK: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// [`read_check`], or a test's choice on this thread.
pub(in crate::emit) fn read_check_wanted() -> bool {
    TEST_READ_CHECK.with(std::cell::Cell::get).unwrap_or_else(read_check)
}

/// A read of a promoted view as the card made it both ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadChecked {
    /// The program's hash.
    pub program: u64,
    /// The table's root parameter and the view's dword in it.
    pub table: u8,
    pub dword: u32,
    /// A shader resource view, not a constant view.
    pub srv: bool,
    /// The byte of the view, and the dword each way gave for it: of a read of more dwords the
    /// first that differs, or its first.
    pub offset: u32,
    pub constant: u32,
    pub raw: u32,
}

impl ReadChecked {
    pub fn same(&self) -> bool {
        self.constant == self.raw
    }
}

/// The dwords an entry's place and mark are made of that the translation knows: the program's hash
/// and the view's place.
fn known(program: u64, place: u32) -> [u32; 2] {
    let (hi, lo) = ((program >> 32) as u32, program as u32);
    [lo ^ hi ^ place.wrapping_mul(0x9e37_79b1), lo ^ hi ^ place ^ MARK]
}

/// What entry `d` of the check's buffer says; `None` where nothing was stored, or where two reads
/// stored at once and the entry has something of each.
pub fn read_check_read(d: [u32; READ_CHECK_DWORDS as usize]) -> Option<ReadChecked> {
    let [lo, hi, place, offset, constant, raw, _, mark] = d;
    let program = u64::from(hi) << 32 | u64::from(lo);
    (mark == known(program, place)[1] ^ offset ^ constant ^ raw).then_some(ReadChecked {
        program,
        table: (place >> 24) as u8,
        dword: place & (SRV - 1),
        srv: place & SRV != 0,
        offset,
        constant,
        raw,
    })
}

impl Lower<'_> {
    /// Checks the dwords `xs` a promoted view gave for its bytes at `at` (a dword each): read by the
    /// path of a view that is not promoted too, and both answers stored. `guard`: the lanes whose
    /// read counts (the others' offsets are no offsets).
    pub(super) fn check_read(
        &mut self,
        site: Site,
        src: &Source,
        at: &[V],
        xs: &[V],
        guard: Option<V>,
    ) -> Result<(), Why> {
        let Some(place) = self.table_place(src) else { return Ok(()) };
        if self.checked == MOST {
            SITES[1].fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        self.checked += 1;
        SITES[0].fetch_add(1, Ordering::Relaxed);
        let srv = self.promoted_srvs.contains(&place);
        let raw = if srv {
            let h = self.handle(site, src, false, (11, 0))?;
            let shift = self.view_shift(src)?;
            let mut raw = Vec::new();
            for &a in at {
                let a = match shift {
                    Some(shift) => self.shifted(a, shift),
                    None => a,
                };
                raw.push(self.raw_dword(h, a));
            }
            raw
        } else {
            let Some((h, from)) = self.table_constants(src)? else { return Ok(()) };
            at.iter().map(|&a| self.constants_dword(h, from, a)).collect()
        };
        let c = self.cur;
        let (Some(&at0), Some(&x0), Some(&raw0)) = (at.first(), xs.first(), raw.first()) else {
            return Ok(());
        };
        let mut saw = [at0, x0, raw0];
        let mut differs = self.s.m.bool(false);
        for k in (0..xs.len()).rev() {
            let ne = self.s.m.cmp(c, pred::NE, xs[k], raw[k]);
            for (s, v) in saw.iter_mut().zip([at[k], xs[k], raw[k]]) {
                *s = self.s.m.select(c, ne, v, *s);
            }
            differs = self.s.m.bin(c, Bin::Or, differs, ne);
        }
        let [offset, constant, other] = saw;
        let program = super::super::by_hash::current_hash();
        let place = u32::from(place.0) << 24 | place.1 & (SRV - 1) | if srv { SRV } else { 0 };
        let [spread, mark] = known(program, place).map(|k| self.s.m.i32(k));
        // The entry: by program, place and byte, in the half its answers say.
        let odd = self.s.m.i32(0x85eb_ca6b);
        let e = self.s.m.bin(c, Bin::Mul, offset, odd);
        let e = self.s.m.bin(c, Bin::Xor, e, spread);
        let top = self.s.m.i32(32 - (READ_CHECK_ENTRIES / 2).trailing_zeros());
        let e = self.s.m.bin(c, Bin::LShr, e, top);
        let (half, none) = (self.s.m.i32(READ_CHECK_ENTRIES / 2), self.s.m.i32(0));
        let half = self.s.m.select(c, differs, half, none);
        let e = self.s.m.bin(c, Bin::Or, e, half);
        let bytes = self.s.m.i32((4 * READ_CHECK_DWORDS).trailing_zeros());
        let mut to = self.s.m.bin(c, Bin::Shl, e, bytes);
        if let Some(guard) = guard {
            // (a store past the view's end does nothing)
            let past = self.s.m.i32(READ_CHECK_ENTRIES * READ_CHECK_DWORDS * 4);
            to = self.s.m.select(c, guard, to, past);
        }
        let m = self.s.m.bin(c, Bin::Xor, offset, constant);
        let m = self.s.m.bin(c, Bin::Xor, m, other);
        let mark = self.s.m.bin(c, Bin::Xor, m, mark);
        let [lo, hi, place] = [program as u32, (program >> 32) as u32, place].map(|k| self.s.m.i32(k));
        self.s.store_report(c, to, [lo, hi, place, offset, constant, other, none, mark]);
        Ok(())
    }

    /// The dword at byte `a` of raw buffer `h`, in the current block.
    fn raw_dword(&mut self, h: V, a: V) -> V {
        let c = self.cur;
        let (u, mask, align) = (self.s.m.undef(self.s.t.i32), self.s.m.i8(1), self.s.m.i32(4));
        let r = self.s.op(c, "rawBufferLoad.f32", Attr::ReadOnly, self.s.t.res_ret, 139, &[h, a, u, mask, align]);
        let x = self.s.m.extract(c, r, 0);
        self.as_int(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry as a program stores it: what [`Lower::check_read`] computes, on the CPU.
    fn entry(r: ReadChecked) -> (u32, [u32; READ_CHECK_DWORDS as usize]) {
        let place = u32::from(r.table) << 24 | r.dword | if r.srv { SRV } else { 0 };
        let [spread, mark] = known(r.program, place);
        let e = (r.offset.wrapping_mul(0x85eb_ca6b) ^ spread) >> (32 - (READ_CHECK_ENTRIES / 2).trailing_zeros());
        let half = if r.same() { 0 } else { READ_CHECK_ENTRIES / 2 };
        let mark = r.offset ^ r.constant ^ r.raw ^ mark;
        (e | half, [r.program as u32, (r.program >> 32) as u32, place, r.offset, r.constant, r.raw, 0, mark])
    }

    #[test]
    fn an_entry_says_what_was_read() {
        for srv in [false, true] {
            for (constant, raw) in [(7, 7), (0, 0x3f80_0000), (u32::MAX, 0)] {
                let r = ReadChecked { program: 0x19ac_d330_0123_4567, table: 3, dword: 1032, srv, offset: 48, constant, raw };
                let (e, d) = entry(r);
                assert_eq!(read_check_read(d), Some(r));
                assert_eq!(e < READ_CHECK_ENTRIES / 2, r.same());
                assert!(e < READ_CHECK_ENTRIES);
                // an entry with a dword of another read's is none
                for k in [0, 1, 2, 3, 4, 5, 7] {
                    let mut torn = d;
                    torn[k] ^= 0x10;
                    assert_eq!(read_check_read(torn), None, "dword {k}");
                }
            }
        }
        assert_eq!(read_check_read([0; 8]), None, "nothing stored");
    }

    /// The reads of a program lie apart: 64 offsets of 8 places, 512 reads, in a half of 16,384.
    #[test]
    fn reads_of_one_program_lie_apart() {
        let mut taken = std::collections::BTreeSet::new();
        for place in 0..8 {
            for k in 0..64 {
                let r = ReadChecked {
                    program: 0x2af1_5279_89ab_cdef,
                    table: 1,
                    dword: 8 * place,
                    srv: false,
                    offset: 16 * k,
                    constant: 0,
                    raw: 0,
                };
                taken.insert(entry(r).0);
            }
        }
        assert!(taken.len() > 480, "{}", taken.len());
    }

    #[test]
    fn off_unless_turned_on() {
        if std::env::var_os("LARP_READ_CHECK").is_none() {
            assert!(!read_check_wanted());
        }
        TEST_READ_CHECK.set(Some(true));
        assert!(read_check_wanted());
        TEST_READ_CHECK.set(None);
    }
}
