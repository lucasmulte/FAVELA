//! What a pass of our own needs once (its compiled shader, its pipeline),
//! made on a thread of its own from the first ask on, so that no thread of
//! the title's waits for the compiler: the driver's alone took 5 seconds of
//! the title's recording thread the first time the sharpening was turned on
//! in the menu. Until it is made the pass is left out of the frames, as its
//! caller says.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// One such thing: `None` from [`Aside::ask`] until it is made.
pub(crate) struct Aside<T> {
    made: OnceLock<T>,
    begun: AtomicBool,
}

impl<T> Aside<T> {
    pub(crate) const fn new() -> Aside<T> {
        Aside { made: OnceLock::new(), begun: AtomicBool::new(false) }
    }

    /// The thing, if it is made; else `begin` is called at the first ask,
    /// to have it made elsewhere ([`thread`]) and handed to
    /// [`Aside::done`]. One whose thread could not be started (`begin`
    /// false) is asked for again at the next.
    pub(crate) fn ask(&self, begin: impl FnOnce() -> bool) -> Option<&T> {
        if let Some(made) = self.made.get() {
            return Some(made);
        }
        if !self.begun.load(Ordering::Relaxed) && !self.begun.swap(true, Ordering::AcqRel) && !begin() {
            self.begun.store(false, Ordering::Release);
        }
        None
    }

    /// It is made (the first one stands).
    pub(crate) fn done(&self, made: T) {
        let _ = self.made.set(made);
    }
}

/// `make` on a thread named `name`; false if there is no thread for it. The
/// freeze report says that thread makes a pipeline
/// ([`crate::stall::own_pipeline`], in the makers).
pub(crate) fn thread(name: &str, make: impl FnOnce() + Send + 'static) -> bool {
    match std::thread::Builder::new().name(name.to_owned()).spawn(make) {
        Ok(_) => true,
        Err(error) => {
            tracing::warn!(%error, name, "no thread to make a pipeline of ours: asked for again at the next frame");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Aside, thread};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    /// No ask waits for the making: each answers "not yet" while it runs,
    /// one making is begun, and what it made is there afterwards.
    #[test]
    fn an_ask_never_waits_and_begins_one_making() {
        static THING: Aside<u32> = Aside::new();
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let (go, wait) = mpsc::channel::<()>();
        let (end, ended) = mpsc::channel::<()>();
        let mut channels = Some((wait, end));
        for _ in 0..5 {
            let got = THING.ask(|| {
                let (wait, end) = channels.take().expect("begun once");
                thread("aside-test", move || {
                    wait.recv().unwrap();
                    MADE.fetch_add(1, Ordering::Relaxed);
                    THING.done(7);
                    end.send(()).unwrap();
                })
            });
            assert_eq!(got, None);
        }
        go.send(()).unwrap();
        ended.recv().unwrap();
        assert_eq!(THING.ask(|| panic!("made already")), Some(&7));
        assert_eq!(MADE.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_making_with_no_thread_is_asked_for_again() {
        let thing: Aside<u32> = Aside::new();
        assert_eq!(thing.ask(|| false), None);
        assert_eq!(thing.ask(|| true), None);
        assert_eq!(thing.ask(|| panic!("begun")), None);
        thing.done(1);
        thing.done(2);
        assert_eq!(thing.ask(|| panic!("made")), Some(&1));
    }
}
