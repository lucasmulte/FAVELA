//! A save the title is making is let end before the game does. From Mandy's `leaving.rs` (`c8bfdef0`, OreoFR, GPL-3.0-or-later), of which this is the
//! part for a window that is closed.
//!
//! The title makes a save over many of its updates, and only what it had handed in was waited for ([`super::saves::settle`]): whoever closed the window
//! right after a save kept the one before. Here the title is asked whether it makes one, with a function of its own for its scripts, on its script
//! thread ([`crate::scripthook`]); the end waits on a thread of ours. `LARP_SAVE_AT_END=0`: it is not asked.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use super::saves;
use super::tasks::lock;
use crate::scripthook::{self, Native};

/// Whether a save is being made: takes nothing, answers in the first slot. Its length and FNV-1a, for it is compared before it is called.
const IS_SAVING: usize = 0x446_00C0;
const IS_SAVING_CODE: (usize, u64) = (77, 0x4c2e_7b10_5f0b_80ab);

/// Longer than any frame, a stall of the picture included.
const ANSWERS_IN: Duration = Duration::from_secs(4);
/// Whoever closes the window of a game that hangs is not to wait long for it.
const AT_FIRST: Duration = Duration::from_secs(1);
/// The most a save under way holds up the end of the game, all in all.
const ENDS_MOST: Duration = Duration::from_secs(10);
/// How often the title is asked.
const LOOK: Duration = Duration::from_millis(150);

/// The title can be asked.
static PROVIDED: AtomicBool = AtomicBool::new(false);
/// A question waits: all that the title's update reads while none does.
static WAITS: AtomicBool = AtomicBool::new(false);
static ANSWER: Mutex<Option<bool>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();
/// The stories that are whole on the disk.
static WRITTEN: AtomicU64 = AtomicU64::new(0);

/// A story is on disk as a whole.
pub(super) fn written() {
    WRITTEN.fetch_add(1, Relaxed);
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

/// The title is asked from now on, if its function is the one known. After [`scripthook::install`], before the title runs.
pub(crate) fn install() {
    if std::env::var("LARP_SAVE_AT_END").is_ok_and(|v| v.trim() == "0") {
        return tracing::info!("saves: a save under way is not waited for at the end (LARP_SAVE_AT_END=0)");
    }
    let base = scripthook::base();
    if base == 0 {
        return tracing::info!("saves: a save under way is not waited for at the end: the script update is not hooked");
    }
    // SAFETY: inside the program that is mapped at `base`, whose build the hook has compared.
    let code = unsafe { std::slice::from_raw_parts((base + IS_SAVING) as *const u8, IS_SAVING_CODE.0) };
    if fnv(code) != IS_SAVING_CODE.1 {
        return tracing::warn!("saves: a save under way is not waited for at the end: the title's code is not the one known at +{IS_SAVING:#x}");
    }
    scripthook::each_update(on_update);
    PROVIDED.store(true, Release);
    tracing::info!("saves: a save under way is let end before the game does");
}

/// On the title's script thread, after its update.
fn on_update() {
    if !WAITS.load(Acquire) {
        return;
    }
    // SAFETY: the title's script thread, in a turn; a function that takes nothing, compared in `install`.
    does(|| unsafe { scripthook::call(Native { rva: IS_SAVING, hash: 0 }, &[]) }[0] as u32 != 0);
}

fn does(saving: impl FnOnce() -> bool) {
    // (One of several threads that come by.)
    if !WAITS.swap(false, AcqRel) {
        return;
    }
    let saving = saving();
    *lock(&ANSWER) = Some(saving);
    ANSWERED.notify_all();
}

/// What the end goes by: the title, the disk and the clock.
trait World {
    fn now(&self) -> Duration;
    fn wait(&mut self, most: Duration);
    /// Whether the title makes a save; none where it gave no answer `within` that time.
    fn saving(&mut self, within: Duration) -> Option<bool>;
    fn written(&self) -> u64;
    /// Something handed in is not on the disk yet.
    fn writes(&self) -> bool;
}

/// What became of a save the title was making as the game had to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// The title is through with it.
    Done,
    /// The title fell silent, or took too long, and a save is whole on the disk since.
    Kept,
    /// The same, and none is.
    Unknown,
}

/// One that does not answer is not waited for (what it has handed in is, as at every end); one that said it saves has longer, unless the save is on the
/// disk already. None where it was making none.
fn let_end(w: &mut impl World) -> Option<Ended> {
    let (from, mark) = (w.now(), w.written());
    let (mut was, mut silent) = (false, Duration::ZERO);
    loop {
        let asked = w.now();
        match w.saving(AT_FIRST.min((from + ENDS_MOST).saturating_sub(asked))) {
            Some(true) => (was, silent) = (true, Duration::ZERO),
            None if was => silent += w.now() - asked,
            _ => return was.then_some(Ended::Done),
        }
        let (written, over) = (w.written() > mark, w.now() >= from + ENDS_MOST);
        if written && (over || silent >= AT_FIRST) {
            return Some(Ended::Kept);
        }
        if over || silent >= ANSWERS_IN && !w.writes() {
            return Some(Ended::Unknown);
        }
        w.wait(LOOK);
    }
}

struct Title(Instant);

impl World for Title {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn wait(&mut self, most: Duration) {
        std::thread::sleep(most);
    }

    fn saving(&mut self, within: Duration) -> Option<bool> {
        if !PROVIDED.load(Acquire) {
            return None;
        }
        let mut answer = lock(&ANSWER);
        *answer = None;
        WAITS.store(true, Release);
        let (mut answer, _) = ANSWERED.wait_timeout_while(answer, within, |a| a.is_none()).unwrap_or_else(|e| e.into_inner());
        // (Not asked any more: it would be done when nobody waits for it.)
        WAITS.store(false, Release);
        answer.take()
    }

    fn written(&self) -> u64 {
        WRITTEN.load(Relaxed)
    }

    fn writes(&self) -> bool {
        saves::writes()
    }
}

/// Before the title is put aside: suspended, it goes no further with a save. Not on the title's own threads, nor after a crash: it waits for its update.
pub(super) fn a_save_is_let_end() {
    let mut title = Title(Instant::now());
    let Some(ended) = let_end(&mut title) else { return };
    let ms = title.now().as_millis() as u64;
    match ended {
        Ended::Done => tracing::info!(ms, "saves: the save the title was making was waited for"),
        Ended::Kept => tracing::info!(ms, "saves: the title was making a save and says no more: it is on the disk"),
        Ended::Unknown => tracing::warn!(ms, "saves: the title was making a save and did not come to its end: it may be lost"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    struct Fake {
        now: Duration,
        /// It makes a save until then, answers until then, has it on the disk then, and begins to write it then.
        saving_until: Duration,
        answers_until: Duration,
        written_at: Option<Duration>,
        writes_from: Option<Duration>,
    }

    fn title(saving_until: Duration, written_at: Option<Duration>) -> Fake {
        Fake { now: at(0), saving_until, answers_until: Duration::MAX, written_at, writes_from: None }
    }

    impl World for Fake {
        fn now(&self) -> Duration {
            self.now
        }
        fn wait(&mut self, most: Duration) {
            self.now += most;
        }
        fn saving(&mut self, within: Duration) -> Option<bool> {
            if self.now >= self.answers_until {
                self.now += within;
                return None;
            }
            self.now += at(16);
            Some(self.now < self.saving_until)
        }
        fn written(&self) -> u64 {
            7 + u64::from(self.written_at.is_some_and(|w| self.now >= w))
        }
        fn writes(&self) -> bool {
            self.writes_from.is_some_and(|w| self.now >= w) && self.written_at.is_none_or(|w| self.now < w)
        }
    }

    #[test]
    fn the_end_waits_for_a_save_the_title_is_making() {
        let mut t = title(at(4_000), Some(at(900)));
        assert_eq!(let_end(&mut t), Some(Ended::Done));
        assert!(t.now >= at(4_000) && t.now < at(4_500));
        for (written, ended) in [(None, Ended::Unknown), (Some(at(900)), Ended::Kept)] {
            let mut t = title(Duration::MAX, written);
            assert_eq!(let_end(&mut t), Some(ended), "given up");
            assert!(t.now >= ENDS_MOST && t.now < ENDS_MOST + at(200), "ten seconds, all in all: {:?}", t.now);
        }
        // One that makes none, and one that never answers.
        let mut t = title(at(0), None);
        assert_eq!((let_end(&mut t), t.now < at(100)), (None, true));
        let mut t = Fake { answers_until: at(0), ..title(Duration::MAX, None) };
        assert_eq!((let_end(&mut t), t.now), (None, AT_FIRST));
    }

    /// The title said that it saves, and then nothing any more: the disk knows whether it was kept.
    #[test]
    fn a_title_that_falls_silent_is_not_believed_to_have_lost_its_save() {
        let silent = |written, writes| Fake { answers_until: at(1_500), writes_from: writes, ..title(Duration::MAX, written) };
        let mut t = silent(Some(at(1_400)), Some(at(300)));
        assert_eq!(let_end(&mut t), Some(Ended::Kept));
        assert!(t.now < at(3_000), "{:?}", t.now);
        let mut t = silent(Some(at(6_000)), Some(at(300)));
        assert_eq!(let_end(&mut t), Some(Ended::Kept), "a slow disk");
        assert!(t.now < at(8_000), "{:?}", t.now);
        let mut t = silent(None, None);
        assert_eq!(let_end(&mut t), Some(Ended::Unknown));
        assert!(t.now >= at(1_500) + ANSWERS_IN && t.now < at(7_500), "{:?}", t.now);
    }

    /// The question goes to the thread that updates and comes back; one that has no updates any more is not asked later.
    #[test]
    fn the_title_is_asked_on_its_own_thread() {
        PROVIDED.store(true, Release);
        let updates = std::thread::spawn(|| {
            let (began, mut asked) = (Instant::now(), 0);
            while asked < 4 && began.elapsed() < at(10_000) {
                does(|| {
                    asked += 1;
                    asked < 4
                });
                std::thread::sleep(at(1));
            }
            asked
        });
        a_save_is_let_end();
        assert_eq!(updates.join().unwrap(), 4, "asked until it makes none any more");
        let began = Instant::now();
        a_save_is_let_end();
        assert!((at(900)..at(3_000)).contains(&began.elapsed()), "{:?}", began.elapsed());
        does(|| panic!("nobody waits for it"));
        PROVIDED.store(false, Release);
    }
}
