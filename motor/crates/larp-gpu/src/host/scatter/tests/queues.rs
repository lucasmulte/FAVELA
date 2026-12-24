//! The host's own calls for a send ([`Host::copies_and_scatter`], with
//! `copy_send_refs`, `copies_behind_scatter` and `scatter_send` in it, and
//! [`Host::behind_copies`]) on its three queues, on Windows' software device:
//! not the rules played ([`order`]'s own test), the engine's code.
//!
//! The host here is the process's ([`HOST`]), as the lists, the allocators and
//! the upload memory ask for it: each test runs in a process of its own
//! ([`alone`]), and never on a card.

use super::*;

/// Whether this process is the one started for the test `name` (below
/// `host::scatter::tests`) alone. Else starts it, and it has to pass there.
pub(super) fn alone(name: &str) -> bool {
    const CHILD: &str = "LARP_TEST_SCATTER_HOST_CHILD";
    if std::env::var(CHILD).as_deref() == Ok(name) {
        return true;
    }
    let out = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", &format!("host::scatter::tests::{name}"), "--include-ignored", "--nocapture"])
        .env(CHILD, name)
        .output()
        .expect("the test binary started again");
    let (said, wrong) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    println!("{said}");
    assert!(out.status.success() && said.contains("test result: ok. 1 passed;"), "{wrong}");
    false
}

/// `copies` as the feed queues them, out of the upload buffers `ups`.
pub(super) fn queued(copies: &[Span], ups: &[ID3D12Resource]) -> Vec<Queued> {
    copies
        .iter()
        .map(|c| Queued {
            buffer: ups[c.source as usize].clone(),
            offset: c.src,
            arena: None,
            at: c.dst,
            len: c.len,
            order: 0,
            aside: 0,
        })
        .collect()
}

/// A host on a rig's device, made the process's.
pub(super) struct Engine {
    pub(super) rig: Rig,
    pub(super) host: &'static Host,
    number: std::cell::Cell<u64>,
}

impl Engine {
    pub(super) fn new(rig: Rig) -> Engine {
        assert!(HOST.get().is_none(), "only in a process of its own");
        // SAFETY: a plain fence.
        let fence = || unsafe { rig.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        let zero = || std::sync::atomic::AtomicU64::new(0);
        let host = Host {
            device: rig.device.clone(),
            queues: [rig.queue(D3D12_COMMAND_LIST_TYPE_DIRECT), rig.queue(crate::queues::compute_type())],
            fences: [fence(), fence()],
            submitted: Mutex::new([0; 2]),
            signalled: [zero(), zero()],
            waited: Mutex::new([0; 2]),
            ordered: [zero(), zero()],
            sends_made: std::sync::atomic::AtomicBool::new(false),
            sends_at: zero(),
            copy_queue: rig.queue(D3D12_COMMAND_LIST_TYPE_COPY),
            copy_fence: fence(),
            copy_sent: zero(),
            copy_waited: Mutex::new([0; 2]),
            tiles_fence: fence(),
            tiles_sent: zero(),
            tiles_waited: zero(),
            event: HANDLE::default(),
            rtv_size: 0,
            messages: None,
            presenter: Mutex::new(None),
            adapter: None,
            copy_enhanced_barrier: enhanced(&rig.device),
        };
        let host = HOST.get_or_init(|| Some(host)).as_ref().unwrap();
        Engine { rig, host, number: std::cell::Cell::new(0) }
    }

    /// A submission's copies into the fed heap `to`, as `small_and_heap_send`
    /// sends them; with `pass`, the switch on. Whether a pass laid them.
    pub(super) fn send(&self, to: &ID3D12Resource, queued: &[Queued], pass: bool) -> bool {
        let number = self.number.get() + 1;
        self.number.set(number);
        STARTED.store(number, Ordering::Release);
        let ready = if pass { self.host.scatter_asked(number, to, queued, true, || true) } else { None };
        let copies: Vec<CopyRef<'_>> = match &ready {
            Some(ready) => ready.native(queued, to).collect(),
            None => queued
                .iter()
                .map(|q| CopyRef { class: CopyClass::Heap, to, from: &q.buffer, offset: q.offset, at: q.at, len: q.len })
                .collect(),
        };
        let laid = ready.is_some();
        self.host.copies_and_scatter(number, &copies, ready);
        laid
    }

    /// Everything sent has run.
    pub(super) fn idle(&self) {
        for queue in [&self.host.copy_queue, &self.host.queues[0], &self.host.queues[1]] {
            self.rig.wait(queue);
        }
        FINISHED.store(self.number.get(), Ordering::Release);
    }

    /// The first `len` bytes of `from`, with nothing running.
    pub(super) fn read(&self, from: &ID3D12Resource, len: u64) -> Vec<u8> {
        let back = self.rig.buffer(D3D12_HEAP_TYPE_READBACK, len);
        let (_memory, list) = self.rig.list(D3D12_COMMAND_LIST_TYPE_DIRECT);
        let mut data = std::ptr::null_mut();
        // SAFETY: live buffers; the list has run when the bytes are read.
        unsafe {
            list.CopyBufferRegion(&back, 0, from, 0, len);
            self.rig.run(&self.host.queues[crate::queues::GRAPHICS], &list);
            back.Map(0, None, Some(&mut data)).unwrap();
            std::slice::from_raw_parts(data.cast::<u8>(), len as usize).to_vec()
        }
    }
}

/// The waits a round leaves out, to see that the test finds it: each is taken
/// for put already, in the place that remembers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Without {
    Nothing,
    CopiesWait,
    ComputeWait,
    GraphicsWait,
}

/// The fed heap here: a few lines ([`order::LINE`]).
const ROOM: u64 = 4 * order::LINE;
const STEPS: usize = 12;

/// Submissions thrown by dice to the engine's own calls, each writing its
/// number in every byte it writes, a later one the higher, and each followed
/// by a list that reads the whole heap on the submission's queue. The queues
/// are held at places thrown by dice and let go one after another, so that
/// each runs as far ahead of the others as its waits let it. A list may read
/// newer bytes than its submission's (a held queue's reads late), never older.
fn round(engine: &Engine, dice: &mut Dice, without: Without, sources: &[ID3D12Resource], to: &ID3D12Resource) -> Result<(), &'static str> {
    let (rig, host) = (&engine.rig, engine.host);
    let (graphics, compute) = (crate::queues::GRAPHICS, crate::queues::COMPUTE);
    let zeros = rig.upload(ROOM).0;
    let back = rig.buffer(D3D12_HEAP_TYPE_READBACK, ROOM * STEPS as u64);
    let (_memory, list) = rig.list(D3D12_COMMAND_LIST_TYPE_DIRECT);
    // SAFETY: live buffers of the test's own.
    unsafe { list.CopyBufferRegion(to, 0, &zeros, 0, ROOM) };
    rig.run(&host.queues[graphics], &list);
    let mut expected = vec![0u8; ROOM as usize];
    let (mut gates, mut lists, mut least): (Vec<ID3D12Fence>, Vec<_>, Vec<Vec<u8>>) = (Vec::new(), Vec::new(), Vec::new());
    // (The lengths `thrown` cuts from; the bytes are the uploads'.)
    let lengths = [vec![0u8; 9_000]];
    for step in 0..STEPS {
        if dice.below(3) == 0 {
            // SAFETY: a plain fence, signalled below.
            unsafe {
                let gate: ID3D12Fence = rig.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                [&host.queues[graphics], &host.queues[compute], &host.copy_queue][dice.below(3) as usize].Wait(&gate, 1).unwrap();
                gates.push(gate);
            }
        }
        let queue = if dice.below(3) == 0 { compute } else { graphics };
        // (A send of few copies has too few pieces, and goes the old way.)
        let many = [0, 3, 200, 200][dice.below(4) as usize];
        let mut copies = thrown(dice, many, ROOM, &lengths);
        copies.retain(|c| c.len != 0);
        for c in &copies {
            expected[c.dst as usize..(c.dst + c.len) as usize].fill(step as u8 + 1);
        }
        let told = |order: &mut Order| match without {
            Without::CopiesWait => order.copies_wait([(to.as_raw() as usize, 0, ROOM)].into_iter()),
            _ => None,
        };
        let _ = told(&mut STATE.lock().unwrap().order);
        let waited = || host.copy_waited.lock().unwrap();
        let before = waited()[graphics];
        if without == Without::GraphicsWait {
            waited()[graphics] = u64::MAX;
        }
        if !copies.is_empty() {
            engine.send(to, &queued(&copies, &sources[step..=step]), queue == graphics);
        }
        if without == Without::GraphicsWait {
            waited()[graphics] = before;
        }
        if without == Without::ComputeWait {
            let _ = STATE.lock().unwrap().order.compute_waits();
        }
        host.behind_copies(queue);
        let kind = if queue == compute { crate::queues::compute_type() } else { D3D12_COMMAND_LIST_TYPE_DIRECT };
        let (memory, list) = rig.list(kind);
        // SAFETY: live buffers and lists of the test's own, kept until all has run.
        unsafe {
            list.CopyBufferRegion(&back, step as u64 * ROOM, to, 0, ROOM);
            list.Close().unwrap();
            host.queues[queue].ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        }
        lists.push((memory, list));
        least.push(expected.clone());
    }
    while !gates.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(2));
        let gate = gates.swap_remove(dice.below(gates.len() as u64) as usize);
        // SAFETY: a live fence.
        unsafe { gate.Signal(1).unwrap() };
    }
    engine.idle();
    let mut data = std::ptr::null_mut();
    // SAFETY: a readback buffer nothing writes any more.
    let read = unsafe {
        back.Map(0, None, Some(&mut data)).unwrap();
        std::slice::from_raw_parts(data.cast::<u8>(), least.len() * ROOM as usize)
    };
    for (got, least) in read.chunks_exact(ROOM as usize).zip(&least) {
        if got.iter().zip(least).any(|(got, least)| got < least) {
            return Err("a list read bytes older than its submission's");
        }
    }
    if engine.read(to, ROOM) == expected { Ok(()) } else { Err("the last write of a byte is not the one left") }
}

#[test]
fn the_engines_own_calls_keep_the_order_of_three_queues() {
    if !alone("queues::the_engines_own_calls_keep_the_order_of_three_queues") {
        return;
    }
    let engine = Engine::new(Rig::new(false));
    let to = engine.rig.buffer(D3D12_HEAP_TYPE_DEFAULT, ROOM);
    let sources: Vec<ID3D12Resource> = (1..=STEPS as u8)
        .map(|value| {
            let (buffer, data) = engine.rig.upload(9_000);
            // SAFETY: the mapping holds them.
            unsafe { data.write_bytes(value, 9_000) };
            buffer
        })
        .collect();
    let mut dice = Dice(20_261_223);
    for n in 0..60 {
        assert_eq!(round(&engine, &mut dice, Without::Nothing, &sources, &to), Ok(()), "round {n}");
    }
    let counted = |at: usize| COUNTS[at].load(Ordering::Relaxed);
    println!(
        "{} passes of {} copies; waits put on the copy queue {}, on the compute queue {}",
        counted(SENDS),
        counted(COPIES),
        counted(COPIES_WAITED),
        counted(COMPUTE_WAITED)
    );
    assert!(counted(SENDS) > 60 && counted(COPIES_WAITED) > 10 && counted(COMPUTE_WAITED) > 10, "the dice throw every case");
    // Each of the three waits is needed: with one of them taken for put
    // already, the same calls leave or read older bytes.
    for without in [Without::CopiesWait, Without::ComputeWait, Without::GraphicsWait] {
        let found = (0..200).find_map(|n| round(&engine, &mut dice, without, &sources, &to).err().map(|why| (n, why)));
        println!("{without:?}: {found:?}");
        assert!(found.is_some(), "{without:?} left out is not seen");
    }
    // SAFETY: plain query.
    unsafe { engine.rig.device.GetDeviceRemovedReason() }.unwrap();
}

/// A host that gives no pass, no memory, no list or a list that does not
/// close: the send goes the old way whole and leaves the same bytes, and the
/// next one is laid by the pass.
#[test]
fn a_send_the_host_refuses_goes_the_old_way_whole() {
    if !alone("queues::a_send_the_host_refuses_goes_the_old_way_whole") {
        return;
    }
    let engine = Engine::new(Rig::new(false));
    let to = engine.rig.buffer(D3D12_HEAP_TYPE_DEFAULT, ROOM);
    let mut dice = Dice(20_261_223);
    let bytes = [(0..9_000).map(|_| dice.below(256) as u8).collect::<Vec<u8>>()];
    let (up, data) = engine.rig.upload(9_000);
    // SAFETY: the mapping holds them.
    unsafe { data.copy_from_nonoverlapping(bytes[0].as_ptr(), bytes[0].len()) };
    let ups = [up];
    // (A new buffer holds zeros.)
    let mut expected = vec![0u8; ROOM as usize];
    let old = || OLD[Old::Host as usize].each_ref().map(|c| c.load(Ordering::Relaxed));
    let laid = || COUNTS[SENDS].load(Ordering::Relaxed);
    for (n, refused) in (0..).zip([REFUSED_PASS, REFUSED_MEMORY, REFUSED_LIST, REFUSED_CLOSE, REFUSED_CLOSE]) {
        for refused in [refused, 0] {
            REFUSED.store(refused, Ordering::Relaxed);
            let mut copies = thrown(&mut dice, 300, ROOM, &bytes);
            copies.retain(|c| c.len != 0);
            laid_in_order(&copies, &bytes, &mut expected);
            let before = (old(), laid());
            assert_eq!(engine.send(&to, &queued(&copies, &ups), true), refused == 0, "refused {refused}");
            engine.host.behind_copies(crate::queues::GRAPHICS);
            engine.idle();
            assert!(engine.read(&to, ROOM) == expected, "refused {refused}, turn {n}");
            let more = if refused == 0 { [0, 0] } else { [1, copies.len() as u64] };
            assert_eq!(old(), [before.0[0] + more[0], before.0[1] + more[1]]);
            assert_eq!(laid(), before.1 + u64::from(refused == 0));
        }
    }
    // SAFETY: plain query.
    unsafe { engine.rig.device.GetDeviceRemovedReason() }.unwrap();
}
