//! FAVELA: the title's pump does not reopen its output for a stall of a fraction of a second.
//!
//! The title's pump (`larp_game::hooks::AudioOutput::stall_check`) reopens the output, which
//! cuts the sound for 0.6 to 1.2 s, as soon as its stream's event has not come for more than
//! 100 ms: on its first late wait it calls each stream's `Reset` (true if one fails), and from
//! the fourth in a row it reopens anyway. In play the PC has such stalls every few seconds
//! (frames of 100 to 270 ms in the same five seconds, owner's 0.6.25 test of 20/12: 64 of 109
//! such windows had a reopening, against 5 of 45 without one), and each one became a second
//! without sound, also on the DualSense's speaker, which plays groups of the same mixer.
//!
//! Here the call of that check is ours: while the stall is younger than [`PATIENCE_MS`] it
//! says no and holds the count under 4, so the stream simply goes on when its events come
//! back; past that, the output is reopened as the title would. A lost or changed device is
//! still reopened at once by the title's `IMMNotificationClient`, which this does not touch.
//! `LARP_AUDIO_PATIENCE=0`: the title's own rule.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use larp_game::hooks::AudioOutput;

/// A stall of the stream shorter than this is waited out.
pub(super) const PATIENCE_MS: u64 = 2_000;

/// Whether short stalls are waited out (`LARP_AUDIO_PATIENCE`; on).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::asked("LARP_AUDIO_PATIENCE").unwrap_or(true))
}

/// What one late wait of the pump decides. Pure.
#[derive(Debug, Default)]
pub(super) struct Patience {
    /// The stall's first late wait.
    since: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Verdict {
    /// Not yet: the count is to be held at this, under the title's 4.
    Wait { hold: u32 },
    /// The stream is dead for long enough: the title reopens (`ms` since the stall began).
    Reopen { ms: u64 },
}

impl Patience {
    /// A late wait, `now` in ms, `stalls` the title's count after its increment (1: the first
    /// since a period on time, as the title zeroes it at every such period).
    pub fn late(&mut self, now: u64, stalls: u32) -> Verdict {
        if stalls <= 1 {
            self.since = None;
        }
        let since = *self.since.get_or_insert(now);
        if now - since < PATIENCE_MS {
            return Verdict::Wait { hold: 1 };
        }
        self.since = None;
        Verdict::Reopen { ms: now - since }
    }
}

static STALLS_ADDR: AtomicU64 = AtomicU64::new(0);
static STATE: std::sync::Mutex<Option<(Instant, Patience)>> = std::sync::Mutex::new(None);
/// Stalls waited out since the last line, and the longest of them (ms).
pub(super) static RIDDEN: AtomicU32 = AtomicU32::new(0);
pub(super) static LONGEST: AtomicU32 = AtomicU32::new(0);
pub(super) static REOPENED: AtomicU32 = AtomicU32::new(0);
/// The stall being waited out began at (ms of [`STATE`]'s clock), or 0.
static OPEN_SINCE: AtomicU64 = AtomicU64::new(0);

/// In place of the title's check, on its audio thread: whether to reopen now.
extern "system" fn late_wait(_manager: usize) -> bool {
    let at = STALLS_ADDR.load(Ordering::Relaxed) as usize;
    if at == 0 {
        return true;
    }
    // SAFETY: the title's dword, in its mapped image, aligned.
    let stalls = unsafe { super::word(at) };
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let (clock, patience) = state.get_or_insert_with(|| (Instant::now(), Patience::default()));
    let now = clock.elapsed().as_millis() as u64 + 1;
    let count = stalls.load(Ordering::Relaxed);
    if count <= 1 {
        // A new stall: the one before ended with a period on time.
        let before = OPEN_SINCE.swap(now, Ordering::Relaxed);
        if before != 0 {
            RIDDEN.fetch_add(1, Ordering::Relaxed);
        }
    }
    match patience.late(now, count) {
        Verdict::Wait { hold } => {
            let began = OPEN_SINCE.load(Ordering::Relaxed);
            LONGEST.fetch_max((now - began.min(now)) as u32 + 100, Ordering::Relaxed);
            stalls.store(hold, Ordering::Relaxed);
            false
        }
        Verdict::Reopen { .. } => {
            OPEN_SINCE.store(0, Ordering::Relaxed);
            REOPENED.fetch_add(1, Ordering::Relaxed);
            true
        }
    }
}

/// Puts [`late_wait`] in the title's pump at `base`. Call before the title runs.
pub(super) fn install(base: usize, o: &AudioOutput) {
    if !on() {
        tracing::info!(target: "larp_gpu::host", "audio: the title reopens its output at any stall of its stream over 100 ms (LARP_AUDIO_PATIENCE=0)");
        return;
    }
    STALLS_ADDR.store((base + o.stalls) as u64, Ordering::Relaxed);
    let mut placed = 0;
    for site in o.stall_check {
        let Ok(bytes) = <&[u8; 5]>::try_from(site.bytes) else { continue };
        // SAFETY: the table is for this exact image (its hash), mapped at `base`; `call_site`
        // compares the call's bytes; `late_wait` has the check's signature (manager in, bool
        // out) and keeps the registers the title keeps; no title code runs yet.
        match unsafe { larp_loader::call_site(base + site.rva, bytes, late_wait as *const () as usize) } {
            Ok(()) => placed += 1,
            Err(e) => tracing::warn!(
                target: "larp_gpu::host",
                "audio: the title's wait at title+{:#x} not changed ({e:?}): there it reopens its output at any stall",
                site.rva
            ),
        }
    }
    if placed == 0 {
        STALLS_ADDR.store(0, Ordering::Relaxed);
        return;
    }
    tracing::info!(
        target: "larp_gpu::host",
        patience_ms = PATIENCE_MS,
        waits = placed,
        "audio: a stall of the title's sound stream is waited out before its output is reopened (LARP_AUDIO_PATIENCE)"
    );
}

/// The stalls waited out and the reopenings let through since the last call.
pub(super) fn taken() -> (u32, u32, u32) {
    (RIDDEN.swap(0, Ordering::Relaxed), LONGEST.swap(0, Ordering::Relaxed), REOPENED.swap(0, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title's rule: the count of late waits from which it reopens.
    const TITLE_MOST: u32 = 4;

    /// The title's own rule, as read in its pump: reopen at the first late wait whose `Reset`
    /// fails, or at the fourth in a row.
    fn title_rule(stalls: u32, reset_fails: bool) -> bool {
        reset_fails || stalls >= TITLE_MOST
    }

    /// One stall of the stream: late waits every `wait` ms after the first 100 ms, until
    /// `long` ms; how many reopenings each rule makes. The title zeroes the count at the period
    /// on time that ends it.
    fn stall(p: &mut Patience, start: u64, long: u64, wait: u64, reset_fails: bool) -> (u32, u32) {
        let (mut title, mut ours, mut stalls_t, mut stalls_o) = (0, 0, 0u32, 0u32);
        let mut t = start + 101;
        while t < start + long {
            stalls_t += 1;
            if title_rule(stalls_t, reset_fails) {
                title += 1;
                break;
            }
            t += wait;
        }
        let mut t = start + 101;
        while t < start + long {
            stalls_o += 1;
            match p.late(t, stalls_o) {
                Verdict::Wait { hold } => stalls_o = hold,
                Verdict::Reopen { .. } => {
                    ours += 1;
                    break;
                }
            }
            t += wait;
        }
        (title, ours)
    }

    /// The owner's log of 20/12: a stall of 100 to 270 ms every 2 to 15 s, 73 reopenings of
    /// 0.6 to 1.2 s in 20 minutes. Each was a reopening by the title's rule; none is by ours.
    #[test]
    fn the_stalls_of_the_owners_log_are_waited_out() {
        let gaps = [2_600u64, 3_600, 2_200, 6_200, 2_200, 13_800, 2_600, 3_200, 2_200, 15_000];
        let longs = [120u64, 199, 178, 118, 270, 251, 105, 115, 160, 140];
        let mut p = Patience::default();
        let (mut t, mut title, mut ours) = (10_000u64, 0, 0);
        // `Reset` on a running stream fails: the title reopens at the first late wait.
        for (&gap, &long) in gaps.iter().zip(&longs).cycle().take(73) {
            let (a, b) = stall(&mut p, t, long, 10, true);
            title += a;
            ours += b;
            t += gap;
        }
        assert_eq!(title, 73, "the title's rule reopens at every stall");
        assert_eq!(ours, 0);
        // Or it does not: then from the fourth late wait, at 131 ms.
        let (mut title, mut ours) = (0, 0);
        for (&gap, &long) in gaps.iter().zip(&longs).cycle().take(73) {
            let (a, b) = stall(&mut p, t, long, 10, false);
            title += a;
            ours += b;
            t += gap;
        }
        assert!(title > 40, "{title}");
        assert_eq!(ours, 0);
    }

    /// A stream that stays dead (no device behind it any more) is reopened, once, after the
    /// patience.
    #[test]
    fn a_dead_stream_is_reopened_after_the_patience() {
        let mut p = Patience::default();
        let mut stalls = 0;
        let mut reopened = Vec::new();
        for t in (101..6_000u64).step_by(10) {
            stalls += 1;
            match p.late(t, stalls) {
                Verdict::Wait { hold } => stalls = hold,
                Verdict::Reopen { ms } => {
                    reopened.push((t, ms));
                    break;
                }
            }
        }
        assert_eq!(reopened.len(), 1);
        let (t, ms) = reopened[0];
        assert!(ms >= PATIENCE_MS && t < 101 + PATIENCE_MS + 20, "{t} {ms}");
    }

    /// The count is held under the title's 4 while waiting, whatever the waits.
    #[test]
    fn the_count_stays_under_the_titles() {
        let mut p = Patience::default();
        let mut stalls = 0;
        for t in (101..1_900u64).step_by(3) {
            stalls += 1;
            match p.late(t, stalls) {
                Verdict::Wait { hold } => {
                    assert!(hold < TITLE_MOST);
                    stalls = hold;
                }
                Verdict::Reopen { .. } => panic!("reopened at {t}"),
            }
        }
    }

    /// A period on time ends the stall: the next one is waited out from its own start.
    #[test]
    fn a_period_on_time_starts_the_patience_again() {
        let mut p = Patience::default();
        assert_eq!(p.late(1_000, 1), Verdict::Wait { hold: 1 });
        assert_eq!(p.late(2_500, 2), Verdict::Wait { hold: 1 });
        // The title zeroed the count at a period on time; the next late wait is its first.
        assert_eq!(p.late(3_200, 1), Verdict::Wait { hold: 1 });
        assert_eq!(p.late(4_000, 2), Verdict::Wait { hold: 1 });
        assert!(matches!(p.late(5_200, 2), Verdict::Reopen { ms: 2_000 }));
    }

    /// The two calls of the title's check (title+0x43A_E1A0), one in each audio loop's wait:
    /// the loop the PCs run (title+0x43A_DC40) reaches it only through title+0x43A_DF07, and the
    /// first change, at title+0x43A_E52A alone, left that loop as it was (owner's 0.6.25 test
    /// and aviso-5: reopenings by the title, no stall waited out).
    #[test]
    fn every_call_of_the_stall_check_is_ours() {
        const CHECK: usize = 0x43A_E1A0;
        let o = &larp_game::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93")
            .and_then(|h| h.audio_mix_unlock.as_ref())
            .expect("the build's entry")
            .output;
        let mut calls: Vec<usize> = o
            .stall_check
            .iter()
            .map(|s| {
                assert_eq!(s.bytes.len(), 5);
                assert_eq!(s.bytes[0], 0xE8);
                let rel = i32::from_le_bytes(s.bytes[1..5].try_into().unwrap());
                assert_eq!((s.rva as i64 + 5 + rel as i64) as usize, CHECK, "title+{:#x} calls the check", s.rva);
                s.rva
            })
            .collect();
        calls.sort_unstable();
        assert_eq!(calls, [0x43A_DF07, 0x43A_E52A]);
    }

    /// The same, read in the title's image when it is on this PC: every `call` to the check in
    /// its code is in the table.
    #[test]
    #[ignore = "needs the title's executable (LARP_TITLE_EXE)"]
    fn every_call_of_the_stall_check_in_the_image_is_ours() {
        let path = std::env::var("LARP_TITLE_EXE").unwrap_or_else(|_| "X:/favela/mini game/game_scarlett_master.exe".into());
        let d = std::fs::read(path).expect("the title's executable");
        let u32_at = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
        let pe = u32_at(0x3C);
        let section = pe + 24 + u16::from_le_bytes(d[pe + 20..pe + 22].try_into().unwrap()) as usize;
        let (size, va, raw) = (u32_at(section + 16), u32_at(section + 12), u32_at(section + 20));
        let text = &d[raw..raw + size];
        let mut found: Vec<usize> = (0..text.len() - 5)
            .filter(|&i| text[i] == 0xE8)
            .map(|i| (i, va + i))
            .filter(|&(i, rva)| (rva as i64 + 5 + i32::from_le_bytes(text[i + 1..i + 5].try_into().unwrap()) as i64) as usize == 0x43A_E1A0)
            .map(|(_, rva)| rva)
            .collect();
        found.sort_unstable();
        let o = &larp_game::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93")
            .and_then(|h| h.audio_mix_unlock.as_ref())
            .expect("the build's entry")
            .output;
        let mut ours: Vec<usize> = o.stall_check.iter().map(|s| s.rva).collect();
        ours.sort_unstable();
        assert_eq!(found, ours);
    }

    #[test]
    fn the_build_has_the_site() {
        let o = &larp_game::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93")
            .and_then(|h| h.audio_mix_unlock.as_ref())
            .expect("the build's entry")
            .output;
        assert_eq!(o.stalls % 4, 0);
    }
}
