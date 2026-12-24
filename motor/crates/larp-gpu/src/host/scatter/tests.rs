//! The pass itself on Windows' software device (no card), beside the copies
//! laid in their order; what sends a send the old way; the host's own calls
//! on its three queues ([`queues`]); and the bench, only run by name
//! ([`bench`]).

use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;

use super::plan::tests::Dice;
use super::*;

mod bench;
mod queues;

/// A device of the test's own, with what makes buffers and runs lists on it.
struct Rig {
    device: ID3D12Device,
    fence: ID3D12Fence,
    /// The last value signalled on `fence`.
    sent: std::cell::Cell<u64>,
}

impl Rig {
    /// On Windows' software device, or with `card` on the fastest card.
    fn new(card: bool) -> Rig {
        // SAFETY: plain object creation.
        unsafe {
            let factory: IDXGIFactory6 = CreateDXGIFactory1().unwrap();
            let adapter: IDXGIAdapter1 = if card {
                factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).unwrap()
            } else {
                factory.EnumWarpAdapter().unwrap()
            };
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).unwrap();
            let device = device.unwrap();
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            Rig { device, fence, sent: std::cell::Cell::new(0) }
        }
    }

    fn buffer(&self, kind: D3D12_HEAP_TYPE, size: u64) -> ID3D12Resource {
        let (flags, state) = match kind {
            D3D12_HEAP_TYPE_UPLOAD => (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_GENERIC_READ),
            D3D12_HEAP_TYPE_READBACK => (D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST),
            _ => (D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON),
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
        let mut out: Option<ID3D12Resource> = None;
        // SAFETY: plain object creation.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out).unwrap() };
        out.unwrap()
    }

    /// An upload buffer, mapped for its life.
    fn upload(&self, size: u64) -> (ID3D12Resource, *mut u8) {
        let buffer = self.buffer(D3D12_HEAP_TYPE_UPLOAD, size);
        let mut data = std::ptr::null_mut();
        // SAFETY: a mappable buffer.
        unsafe { buffer.Map(0, None, Some(&mut data)).unwrap() };
        (buffer, data.cast())
    }

    fn queue(&self, kind: D3D12_COMMAND_LIST_TYPE) -> ID3D12CommandQueue {
        // SAFETY: plain object creation.
        unsafe { self.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap() }
    }

    fn list(&self, kind: D3D12_COMMAND_LIST_TYPE) -> (ID3D12CommandAllocator, ID3D12GraphicsCommandList) {
        // SAFETY: plain object creation.
        unsafe {
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind).unwrap();
            let list = self.device.CreateCommandList(0, kind, &allocator, None).unwrap();
            (allocator, list)
        }
    }

    /// Runs `list`, closed here, and waits for it.
    fn run(&self, queue: &ID3D12CommandQueue, list: &ID3D12GraphicsCommandList) {
        // SAFETY: a list of the test's own; live objects.
        unsafe {
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        }
        self.wait(queue);
    }

    fn wait(&self, queue: &ID3D12CommandQueue) {
        self.sent.set(self.sent.get() + 1);
        // SAFETY: live objects; a null event waits here.
        unsafe {
            queue.Signal(&self.fence, self.sent.get()).unwrap();
            self.fence.SetEventOnCompletion(self.sent.get(), HANDLE::default()).unwrap();
        }
    }
}

/// `r` from one legacy state to another.
fn turn(list: &ID3D12GraphicsCommandList, r: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) {
    // SAFETY: a live buffer; the barrier borrows it for the call.
    unsafe {
        list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: std::mem::transmute_copy(r),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: from,
                    StateAfter: to,
                }),
            },
        }]);
    }
}

/// The host's own barrier behind the pass, where the device takes it.
fn enhanced(device: &ID3D12Device) -> bool {
    let mut has = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
    // SAFETY: the structure the feature names.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS12, (&raw mut has).cast(), size_of_val(&has) as u32)
    };
    asked.is_ok() && has.EnhancedBarriersSupported.as_bool()
}

/// What `copies`, laid in their order over `into`, leave.
fn laid_in_order(copies: &[Span], sources: &[Vec<u8>], into: &mut [u8]) {
    for c in copies {
        let from = &sources[c.source as usize][c.src as usize..(c.src + c.len) as usize];
        into[c.dst as usize..(c.dst + c.len) as usize].copy_from_slice(from);
    }
}

/// A batch thrown by dice into `room` bytes: overlaps, repeats, holes, every
/// phase of both sides against the dword.
fn thrown(dice: &mut Dice, copies: u64, room: u64, sources: &[Vec<u8>]) -> Vec<Span> {
    (0..copies)
        .map(|_| {
            let source = dice.below(sources.len() as u64) as u32;
            let (unit, phase) = [(4, 4), (4, 4), (4, 1), (1, 1)][dice.below(4) as usize];
            let longest = [32, 256, 1_500, 6_000][dice.below(4) as usize];
            let len = dice.below(longest / unit + 1) * unit;
            let of = sources[source as usize].len() as u64;
            // (A multiple of `phase`, up to the last byte of the buffer.)
            let src = dice.below((of - len) / phase + 1) * phase;
            Span { source, src, dst: dice.below((room - len) / unit + 1) * unit, len }
        })
        .collect()
}

/// The whole path of a send on Windows' software device: the plan, the
/// packets, the pass, its barrier and the copies left, over a buffer that held
/// something before. Every byte as the copies laid in their order leave it,
/// those no copy writes included; and past 65,535 packets.
#[test]
fn the_pass_leaves_what_the_copies_leave() {
    let rig = Rig::new(false);
    let pass = Pass::make(&rig.device).unwrap();
    let takes = enhanced(&rig.device);
    println!("the host's own barrier behind the pass: {}", if takes { "run" } else { "not taken by this device" });
    let queue = rig.queue(D3D12_COMMAND_LIST_TYPE_DIRECT);
    let mut dice = Dice(20_261_223);
    // (Lengths of whole dwords, as a structured buffer's.)
    const ROOM: u64 = 700_000;
    let sources: Vec<Vec<u8>> =
        [70_000, 40_004, 9_000].iter().map(|&n| (0..n).map(|_| dice.below(256) as u8).collect()).collect();
    let before: Vec<u8> = (0..ROOM).map(|_| dice.below(256) as u8).collect();
    let ups: Vec<ID3D12Resource> = sources
        .iter()
        .chain([&before])
        .map(|bytes| {
            let (buffer, data) = rig.upload(bytes.len() as u64);
            // SAFETY: the mapping holds them.
            unsafe { data.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
            buffer
        })
        .collect();
    // SAFETY: plain queries.
    let addresses: Vec<u64> = ups.iter().map(|b| unsafe { b.GetGPUVirtualAddress() }).collect();
    let (to, back) = (rig.buffer(D3D12_HEAP_TYPE_DEFAULT, ROOM), rig.buffer(D3D12_HEAP_TYPE_READBACK, ROOM));
    let (packets, packets_at) = rig.upload(2 << 20);
    let mut read = std::ptr::null_mut();
    // SAFETY: a readback buffer may stay mapped.
    unsafe { back.Map(0, None, Some(&mut read)).unwrap() };
    let mut plan = Plan::new();
    let mut counted = [0usize; 4];
    for round in 0..41 {
        // The last: more packets than one dispatch takes.
        let copies: Vec<Span> = if round == 40 {
            (0..70_000).map(|i| Span { source: 0, src: i % 60_000, dst: i * 8, len: 4 }).collect()
        } else {
            thrown(&mut dice, [1, 60, 900][round % 3], ROOM, &sources)
        };
        let mut expected = before.clone();
        laid_in_order(&copies, &sources, &mut expected);
        assert!(plan.make(&copies, [4_096, 64, u64::MAX][round % 3]));
        assert!(plan.packets() * size_of::<Packet>() <= 2 << 20);
        // SAFETY: lists and buffers of the test's own, each run and waited for
        // before the next.
        unsafe {
            write_packets(&plan, packets_at);
            let (_first, list) = rig.list(D3D12_COMMAND_LIST_TYPE_DIRECT);
            list.CopyBufferRegion(&to, 0, &ups[3], 0, ROOM);
            rig.run(&queue, &list);
            let (_second, list) = rig.list(D3D12_COMMAND_LIST_TYPE_DIRECT);
            let dispatches =
                pass.record(&list, &plan, &addresses, packets.GetGPUVirtualAddress(), to.GetGPUVirtualAddress());
            if takes {
                crate::barriers::scatter_to_all(&list);
            }
            rig.run(&queue, &list);
            let (_third, list) = rig.list(D3D12_COMMAND_LIST_TYPE_DIRECT);
            for s in &plan.native {
                list.CopyBufferRegion(&to, s.dst, &ups[s.source as usize], s.src, s.len);
            }
            turn(
                &list,
                &to,
                if plan.native.is_empty() { D3D12_RESOURCE_STATE_COMMON } else { D3D12_RESOURCE_STATE_COPY_DEST },
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            list.CopyBufferRegion(&back, 0, &to, 0, ROOM);
            rig.run(&queue, &list);
            let got = std::slice::from_raw_parts(read.cast::<u8>(), ROOM as usize);
            let wrong = got.iter().zip(&expected).position(|(a, b)| a != b);
            assert_eq!(wrong, None, "round {round}: the first byte that differs");
            assert_eq!(dispatches as usize, plan.groups().iter().map(|g| g.packets.len().div_ceil(DISPATCH_MOST)).sum::<usize>());
            if round == 40 {
                assert_eq!((plan.packets(), dispatches), (70_000, 2));
            }
        }
        counted[0] += copies.len();
        counted[1] += plan.packets();
        counted[2] += plan.native.len();
        counted[3] += plan.groups().iter().flat_map(|g| &g.packets).filter(|p| p.src % 4 != 0).count();
    }
    // SAFETY: plain query.
    unsafe { rig.device.GetDeviceRemovedReason() }.unwrap();
    println!("{} copies: {} packets ({} off a dword), {} copies left", counted[0], counted[1], counted[3], counted[2]);
    assert!(counted.iter().all(|&n| n > 1_000), "{counted:?}: the dice throw every case");
}

/// The buffers are told by the ordinal of the first copy that reads them, and
/// every copy lies where it lay.
#[test]
fn the_copies_are_told_by_their_upload_buffers() {
    let (mut spans, mut sources) = (Vec::new(), Vec::new());
    told([(90, 0, 16, 8), (90, 8, 40, 8), (70, 0, 24, 4), (90, 32, 0, 4)].into_iter(), &mut spans, &mut sources);
    assert_eq!(sources.iter().map(|s| (s.raw, s.first)).collect::<Vec<_>>(), [(90, 0), (70, 2)]);
    assert_eq!(spans.iter().map(|s| (s.source, s.src, s.dst, s.len)).collect::<Vec<_>>(), [
        (0, 0, 16, 8),
        (0, 8, 40, 8),
        (1, 0, 24, 4),
        (0, 32, 0, 4),
    ]);
    // Told again: nothing of the send before stays.
    told([(70, 0, 0, 4)].into_iter(), &mut spans, &mut sources);
    assert_eq!((spans.len(), sources.len(), sources[0].raw), (1, 1, 70));
}

/// Every send whose order or place is not shown goes the old way.
#[test]
fn what_cannot_be_shown_goes_the_old_way() {
    assert_eq!(allowed(true, true), Ok(()));
    assert_eq!(allowed(true, false), Err(Old::Shared));
    assert_eq!(allowed(false, true), Err(Old::Compute));
    assert_eq!(allowed(false, false), Err(Old::Compute));
    let sources = [Source { raw: 1, first: 0, gpu: 0, bytes: 1_024 }];
    let mut plan = Plan::new();
    let mut asked = |copies: &[Span], least| planned(&mut plan, copies, &sources, 4_096, 256, least);
    let copy = |src, dst, len| Span { source: 0, src, dst, len };
    let few: Vec<Span> = (0..4).map(|i| copy(i * 16, i * 64, 16)).collect();
    assert_eq!(asked(&few, 4), Ok(()));
    assert_eq!(asked(&few, 5), Err(Old::Few));
    // Of four pieces one is off a dword and one long: two for the pass.
    let mixed = [copy(0, 0, 16), copy(16, 65, 16), copy(0, 128, 512), copy(32, 1_024, 16)];
    assert_eq!(asked(&mixed, 2), Ok(()));
    assert_eq!(asked(&mixed, 3), Err(Old::Few));
    // Up to the last byte of both buffers, and past either.
    assert_eq!(asked(&[copy(1_008, 4_080, 16)], 1), Ok(()));
    assert_eq!(asked(&[copy(1_009, 0, 16)], 1), Err(Old::Bounds));
    assert_eq!(asked(&[copy(0, 4_084, 16)], 1), Err(Old::Bounds));
    assert_eq!(asked(&[copy(u64::MAX - 3, 0, 16)], 1), Err(Old::Bounds));
}

/// The switch is off where nothing asks for it, and its numbers are read or
/// left as they are.
#[test]
fn the_switch_is_off_unless_asked_for() {
    if std::env::var_os("LARP_FEED_SCATTER").is_none() {
        assert!(!on() && !now());
    }
    assert_eq!(number(None, 7), 7);
    assert_eq!(number(Some(" 512 "), 7), 512);
    assert_eq!(number(Some("many"), 7), 7);
    assert_eq!((SPAN_MOST, PIECES_LEAST), (4_096, 64));
}

/// The part of the engine no test runs, `small_and_heap_send` itself (its
/// copies come from the title): it asks for the pass before a copy of the send
/// goes, and sends copies and pass by the one call that keeps their order,
/// which [`queues`] runs. And the pass is made with the host.
#[test]
fn the_engines_send_goes_by_the_calls_the_tests_run() {
    let source = include_str!("../../host.rs").replace("\r\n", "\n");
    let body = |name: &str| {
        let body = &source[source.find(name).expect(name)..];
        &body[..body.find("\n    }\n").expect(name)]
    };
    let send = body("    fn small_and_heap_send(");
    let at = |what: &str| send.find(what).expect(what);
    assert!(at("self.scatter_ready(") < at("self.copy_execute_recorded("));
    assert!(at("self.copy_execute_recorded(") < at("self.copies_and_scatter(number, &copies, scatter)"));
    for alone in ["self.copy_send_refs(", "self.scatter_send(", "self.behind_copies("] {
        assert!(!send.contains(alone), "{alone}");
    }
    let copies = body("    pub(crate) fn copy_send_refs(");
    let waits = copies.find("self.copies_behind_scatter(copies);").unwrap();
    assert!(waits < copies.find("ExecuteCommandLists").unwrap());
    assert!(body("    fn behind_copies(").contains("self.compute_behind_scatter();"));
    assert!(source.contains("host.scatter_made_ahead();"));
}
