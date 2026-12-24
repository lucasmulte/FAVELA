//! Fences: a 64-bit value and the events waiting for it. Nothing runs on a
//! GPU yet, so only signals (the title's, later our queues') move one.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::object::{self, E_NOTIMPL, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

pub(crate) const FENCE_IIDS: [Iid; 4] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Fence {
    object: Object,
    /// Titles also read it straight from memory, at the fence's GPU
    /// address.
    value: AtomicU64,
    flags: u32,
    /// What waits for the value to reach its own: events to set (handles as
    /// integers) and queues' waits ([`FenceWait`]). Registering and each
    /// signal's publication share this lock.
    waiters: Mutex<Vec<(u64, Completion)>>,
}

enum Completion {
    Event(usize),
    /// A queue's wait: set once a signal reached it, which a later signal
    /// moving the fence back (deferred signals settled in a row, 10 then 5)
    /// does not undo.
    Threshold(Arc<OnceLock<()>>),
}

/// `LARP_FENCE_THRESHOLDS` (default on; read once): a queue's wait for a
/// fence is met by a signal that reached its value even when a later signal
/// moved the fence back before the queue looked ([`FenceWait`]). Ported from
/// larpcity/larp #6859 (ExzoTikStyle). `0`: a wait looks only at the value
/// now, as before.
fn thresholds_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_FENCE_THRESHOLDS").is_none() || larp_core::switch::on("LARP_FENCE_THRESHOLDS");
        if !on {
            tracing::info!(
                target: "larp_gpu::host",
                "LARP_FENCE_THRESHOLDS=0: a queue's fence wait looks only at the value now (a value reached and moved back before it looks is missed)"
            );
        }
        on
    })
}

/// One queue's wait for a fence to reach `target`, holding a reference to
/// the fence until it is let go (larpcity 6e1c82a #3033), and registered
/// with it so a signal that reaches `target` is remembered.
pub(crate) struct FenceWait {
    pub(crate) fence: FenceRef,
    pub(crate) target: u64,
    reached: Option<Arc<OnceLock<()>>>,
}

impl FenceWait {
    /// Registered before anything settles. A wait `behind_work` (the queue
    /// holds something before it) is registered even if the value is there
    /// now: it takes its place in line, and a signal before this one does
    /// not count for it. `None`: not behind work and already reached.
    pub(crate) fn register(this: This, target: u64, behind_work: bool) -> Option<Self> {
        let f = fence(this);
        let mut waiters = f.waiters.lock().unwrap_or_else(|e| e.into_inner());
        if !behind_work && f.value.load(Ordering::Acquire) >= target {
            return None;
        }
        let reached = thresholds_on().then(|| {
            let reached = Arc::new(OnceLock::new());
            waiters.push((target, Completion::Threshold(Arc::clone(&reached))));
            reached
        });
        drop(waiters);
        Some(Self { fence: FenceRef::retain(this), target, reached })
    }

    /// The value is there now (a signal, or a list's bottom-of-pipe write),
    /// or a signal reached it since the wait was registered.
    pub(crate) fn met(&self) -> bool {
        value(self.fence.as_this()) >= self.target || self.reached.as_ref().is_some_and(|r| r.get().is_some())
    }
}

impl Drop for FenceWait {
    fn drop(&mut self) {
        // A signal takes its own registrations away; a direct write, a forced
        // pass at a present or the queue's release ends a wait without one.
        if let Some(reached) = &self.reached
            && reached.get().is_none()
        {
            let f = fence(self.fence.as_this());
            let mut waiters = f.waiters.lock().unwrap_or_else(|e| e.into_inner());
            waiters.retain(|(_, w)| !matches!(w, Completion::Threshold(r) if Arc::ptr_eq(r, reached)));
        }
    }
}

fn fence<'a>(this: This) -> &'a Fence {
    // SAFETY: called from fence methods only.
    unsafe { &*this.cast::<Fence>() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence: made");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        waiters: Mutex::new(Vec::new()),
    });
    object::hand_out(FENCE, fence, iid, &FENCE_IIDS, out)
}

fn set_event(event: usize) {
    crate::timeline::mark(crate::timeline::What::Wake, event as u64, crate::timeline::FENCE);
    // SAFETY: the title passed an event handle.
    unsafe { windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void) };
}

// Ported from larpcity/larp 25234f6 (#4477), GPL-3.0-or-later: the title's
// fence wait blocks on the value with `WaitOnAddress`, and `set` wakes it.
type WakeAddress = unsafe extern "system" fn(*const c_void);
type WaitAddress = unsafe extern "system" fn(*const c_void, *const c_void, usize, u32) -> i32;

struct AddressWait {
    wake: Option<WakeAddress>,
    wait: Option<WaitAddress>,
}

fn address_wait() -> &'static AddressWait {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};

    static API: OnceLock<AddressWait> = OnceLock::new();
    API.get_or_init(|| {
        let name = windows::core::w!("api-ms-win-core-synch-l1-2-0.dll");
        // SAFETY: NUL-terminated library and procedure names. A loaded
        // API set remains available for the life of the process.
        unsafe {
            let mut module = GetModuleHandleW(name.as_ptr());
            if module.is_null() {
                module = LoadLibraryW(name.as_ptr());
            }
            if module.is_null() {
                return AddressWait { wake: None, wait: None };
            }
            type Procedure = unsafe extern "system" fn() -> isize;
            AddressWait {
                wake: GetProcAddress(module, c"WakeByAddressAll".as_ptr().cast())
                    .map(|proc| std::mem::transmute::<Procedure, WakeAddress>(proc)),
                wait: GetProcAddress(module, c"WaitOnAddress".as_ptr().cast())
                    .map(|proc| std::mem::transmute::<Procedure, WaitAddress>(proc)),
            }
        }
    })
}

pub(crate) fn wake_address(addr: *const c_void) {
    if let Some(wake) = address_wait().wake {
        // SAFETY: the live address is a key for waking blocked threads.
        unsafe { wake(addr) };
    }
}

/// Wait for a value change, or the timeout if address waits are unavailable.
///
/// # Safety
///
/// `addr` and `cmp` must be valid, readable, and properly aligned for `size`
/// bytes for the full duration of the call, and `size` must be one of the
/// widths accepted by `WaitOnAddress` (1, 2, 4, or 8 bytes).
pub unsafe fn wait_on_address(addr: *const c_void, cmp: *const c_void, size: usize, timeout_ms: u32) -> bool {
    // A word a thread of the CPU waits on (`LARP_LIST_JOIN`).
    crate::list::cpu_waits(addr as u64);
    if let Some(wait) = address_wait().wait {
        // SAFETY: the caller passes live equally sized values.
        unsafe { wait(addr, cmp, size, timeout_ms) != 0 }
    } else {
        std::thread::sleep(std::time::Duration::from_millis(u64::from(timeout_ms)));
        false
    }
}

/// [`wait_on_address`] for a word of the layer's own that no list writes
/// (a lane of the fed heap, `crate::heapfeed`): not counted as a word the
/// CPU waits on (`LARP_LIST_JOIN`). Where address waits are unavailable
/// it yields.
///
/// # Safety
///
/// As [`wait_on_address`].
pub(crate) unsafe fn wait_on_own_address(addr: *const c_void, cmp: *const c_void, size: usize, timeout_ms: u32) -> bool {
    if let Some(wait) = address_wait().wait {
        // SAFETY: the caller passes live equally sized values.
        unsafe { wait(addr, cmp, size, timeout_ms) != 0 }
    } else {
        std::thread::yield_now();
        false
    }
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        FENCE,
        iid,
        object::is(iid, &FENCE_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Fence>(this)
}

// Porte de larpcity/larp 6e1c82a (#3033), GPL-3.0-or-later.
/// An owned COM reference to a [`Fence`], keeping it alive while a queue holds
/// a wait or signal (or a deferred late signal) against it even if the title
/// releases its own reference first.
pub(crate) struct FenceRef(usize);

impl FenceRef {
    /// Retains an additional COM reference to `this` (a live [`Fence`]).
    pub(crate) fn retain(this: This) -> Self {
        object::add_ref(this);
        Self(this as usize)
    }

    pub(crate) fn as_this(&self) -> This {
        self.0 as This
    }

    pub(crate) fn addr(&self) -> usize {
        self.0
    }
}

impl Drop for FenceRef {
    fn drop(&mut self) {
        release(self.as_this());
    }
}
/// The title's call: the value.
extern "system" fn completed(this: This) -> u64 {
    let _zone = larp_tracy::zone_fine!("fence: completed value");
    fence(this).value.load(Ordering::Acquire)
}
/// The value, for the layer's own looks.
pub(crate) fn value(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}
extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    let _zone = larp_tracy::zone!("fence: SetEventOnCompletion");
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    if fence.value.load(Ordering::Acquire) >= value {
        if !event.is_null() {
            set_event(event as usize);
        }
        return S_OK;
    }
    if event.is_null() {
        // With submissions sent to the card and not waited for
        // (`crate::host::late`) the signal may be behind them: they are
        // settled, which sets it.
        if crate::host::late() {
            drop(waiters);
            crate::host::settle_for_fence();
            if fence.value.load(Ordering::Acquire) >= value {
                return S_OK;
            }
            tracing::warn!(value, "fence: a blocking wait (no event) is not implemented; refused");
            return E_NOTIMPL;
        }
        // shortcut: a null event means "block until reached"; nothing can
        // reach it while no GPU work runs, so fail instead of hanging.
        tracing::warn!(value, "fence: a blocking wait (no event) is not implemented; refused");
        return E_NOTIMPL;
    }
    waiters.push((value, Completion::Event(event as usize)));
    #[cfg(feature = "diagnostics")]
    crate::copystat::fence_asked(event as usize);
    S_OK
}
/// Moves the fence to `value` and sets the events that waited for it.
pub(crate) fn set(this: This, value: u64) {
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    // (`LARP_FRAME_TIMELINE`: before anyone can see it.)
    crate::timeline::mark(crate::timeline::What::Reached, gpu_address(this), value);
    fence.value.store(value, Ordering::Release);
    wake_address((&raw const fence.value).cast());
    crate::framewaits::reached(this as usize, value);
    waiters.retain(|(wanted, completion)| {
        if *wanted > value {
            return true;
        }
        match completion {
            Completion::Event(event) => {
                set_event(*event);
                #[cfg(feature = "diagnostics")]
                crate::copystat::fence_set(*event);
            }
            Completion::Threshold(reached) => {
                let _ = reached.set(());
            }
        }
        false
    });
}
pub(crate) extern "system" fn signal(this: This, value: u64) -> HRESULT {
    set(this, value);
    // A queue may have waited for it: what it held runs now.
    crate::queue::release_held(false, crate::queue::Releaser::Fence);
    S_OK
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}
/// Where the value lives (GPU addresses are CPU addresses).
pub(crate) extern "system" fn gpu_address(this: This) -> u64 {
    (&raw const fence(this).value) as u64
}

/// IUnknown 3, object 4, device child 1, fence 3, fence 1 (2, a console
/// one among them).
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = completed as *const (); // 0x40
    f[9] = set_event_on_completion as *const (); // 0x48
    f[10] = signal as *const (); // 0x50
    f[11] = creation_flags as *const (); // 0x58
    f[12] = gpu_address as *const (); // 0x60
    Table(f)
};

/// Port of larpcity/larp #6859's fence test (ExzoTikStyle).
#[cfg(test)]
mod tests {
    use super::*;

    fn make_fence(initial: u64) -> This {
        let mut out: This = std::ptr::null();
        assert_eq!(create(std::ptr::null(), initial, 0, &FENCE_IIDS[0], &mut out), S_OK);
        out
    }

    #[test]
    fn letting_a_wait_go_keeps_its_peer_and_direct_writes_still_count() {
        let f = make_fence(0);
        let register = |target| FenceWait::register(f, target, false).expect("fence below target");
        assert!(FenceWait::register(f, 0, false).is_none());
        let first = register(10);
        let peer = register(10);
        let higher = register(11);
        drop(first);
        assert_eq!(fence(f).waiters.lock().unwrap().len(), 2);
        set(f, 10);
        set(f, 5);
        assert!(peer.met(), "a value reached and moved back still meets the wait");
        assert!(!higher.met());
        // A list writing the value without a signal.
        fence(f).value.store(11, Ordering::Release);
        assert!(higher.met());
        drop((peer, higher));
        assert!(fence(f).waiters.lock().unwrap().is_empty());
        assert_eq!(release(f), 0);
    }

    #[test]
    fn a_wait_behind_work_does_not_count_a_signal_before_it() {
        let f = make_fence(0);
        set(f, 10);
        let wait = FenceWait::register(f, 10, true).expect("behind work: always registered");
        set(f, 5);
        assert!(!wait.met());
        set(f, 10);
        set(f, 5);
        assert!(wait.met());
        drop(wait);
        assert_eq!(release(f), 0);
    }
}
