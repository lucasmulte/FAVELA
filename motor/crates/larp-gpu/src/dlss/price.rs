//! FAVELA (23/12): the price of Super Resolution's call alone, on this
//! machine's card: no title, and nothing else in the lists.
//!
//! In the title's frame the call takes 2.8 ms (Balanced, 2224x1248 to
//! 3840x2160, an RTX 5090 Laptop), and NVIDIA's guide has no such card. This
//! times the same call, then the call with one thing changed, and prints
//! them; it checks no figure. What comes out cheaper here with the same
//! picture is worth a switch; the rest is the model's own price.
//!
//! `LARP_DLSS_PATH`: the models' folder. With `LARP_DLSS_SAY_MODEL=1` each
//! line has the preset the driver ran in place of the one asked: under
//! NVIDIA App's override every preset asked is the same one.

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::host::transition;

use super::*;

/// Calls not counted, for the model's history and the card's clock, and
/// calls timed.
const WARM: usize = 16;
const TIMED: usize = 120;
/// Lists sent before the card is done with the first: it never waits for one.
const AHEAD: usize = 2;
/// Copied before each call of a cold case: twice the largest cache of a
/// GB203.
const FILL: u64 = 128 << 20;
/// The made-up pictures are one line of noise, begun at one of so many
/// texels.
const SHIFTS: usize = 512;

const TARGET: D3D12_RESOURCE_FLAGS =
    D3D12_RESOURCE_FLAGS(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0 | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0);

/// One way to make the call.
#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    /// The preset asked.
    preset: u32,
    render: [u32; 2],
    output: [u32; 2],
    /// `FFX_*`, as the title's context.
    flags: u32,
    color: DXGI_FORMAT,
    depth: DXGI_FORMAT,
    out: DXGI_FORMAT,
    out_flags: D3D12_RESOURCE_FLAGS,
    /// Whether each call finds the card's caches full of something else.
    cold: bool,
}

/// The title's own call in 4K at Balanced: its flags, its formats.
const TITLE: Case = Case {
    name: "as the title's frame calls it",
    preset: RECOMMENDED,
    render: [2224, 1248],
    output: [3840, 2160],
    flags: FFX_HDR | FFX_DEPTH_INVERTED | FFX_AUTO_EXPOSURE,
    color: DXGI_FORMAT_R16G16B16A16_FLOAT,
    depth: DXGI_FORMAT_R32G8X24_TYPELESS,
    out: DXGI_FORMAT_R16G16B16A16_FLOAT,
    out_flags: TARGET,
    cold: false,
};

fn cases() -> Vec<Case> {
    let size = |name, render, output| Case { name, render, output, ..TITLE };
    let ask = |name, preset| Case { name, preset, ..TITLE };
    vec![
        TITLE,
        Case { name: "the card's caches full of something else", cold: true, ..TITLE },
        Case { name: "an exposure texture, not the model's own", flags: TITLE.flags & !FFX_AUTO_EXPOSURE, ..TITLE },
        Case { name: "output for unordered access only", out_flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, ..TITLE },
        Case { name: "depth as plain R32F", depth: DXGI_FORMAT_R32_FLOAT, ..TITLE },
        Case { name: "output R11G11B10F (another picture)", out: DXGI_FORMAT_R11G11B10_FLOAT, ..TITLE },
        Case { name: "colour R11G11B10F (another picture)", color: DXGI_FORMAT_R11G11B10_FLOAT, ..TITLE },
        Case { name: "not HDR (another picture)", flags: TITLE.flags & !FFX_HDR, ..TITLE },
        // The sizes of the guide's table, to be held against its cards.
        size("Performance to 1080p, in the guide's table", [960, 540], [1920, 1080]),
        size("Performance to 1440p, in the guide's table", [1280, 720], [2560, 1440]),
        size("Performance to 4K, in the guide's table", [1920, 1080], [3840, 2160]),
        size("Quality to 4K", [2560, 1440], [3840, 2160]),
        size("DLAA in 4K", [3840, 2160], [3840, 2160]),
        ask("preset E asked", 5),
        ask("preset J asked", 10),
        ask("preset K asked", 11),
        ask("preset L asked", 12),
        ask("preset M asked", 13),
    ]
}

/// What a case's calls took, in milliseconds: the middle one, and those a
/// tenth from either end.
struct Taken {
    low: f64,
    middle: f64,
    high: f64,
    /// The preset the driver put in place of the one asked.
    ran: Option<String>,
}

fn make(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> ID3D12Resource {
    let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let mut made = None;
    // SAFETY: a description that lives for the call.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }.unwrap();
    made.unwrap()
}

fn buffer(bytes: u64) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    }
}

fn texture(size: [u32; 2], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    }
}

/// `texels` texels of noise: a flat picture is one the card keeps compressed.
/// The floats of a colour and of the motion (in pixels) are 0.5 to 1, the
/// depths those of what is far.
fn noise(format: DXGI_FORMAT, texels: usize) -> Vec<u8> {
    let mut seed = 0x9E37_79B9u32;
    let mut bytes = Vec::with_capacity(8 * texels);
    let half = |r: u32| (0x3800 | r & 0x3FF) as u16;
    for _ in 0..texels {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let r = seed;
        match format {
            DXGI_FORMAT_R16G16B16A16_FLOAT => {
                bytes.extend([half(r), half(r >> 10), half(r >> 20), 0x3C00].into_iter().flat_map(u16::to_le_bytes));
            }
            DXGI_FORMAT_R16G16_FLOAT => bytes.extend([half(r), half(r >> 10)].into_iter().flat_map(u16::to_le_bytes)),
            DXGI_FORMAT_R11G11B10_FLOAT => {
                let [red, green, blue] = [14 << 6 | r & 63, 14 << 6 | r >> 6 & 63, 14 << 5 | r >> 12 & 31];
                bytes.extend((red | green << 11 | blue << 22).to_le_bytes());
            }
            // (Of the depths with a stencil, the first plane.)
            _ => bytes.extend((0.02 + (r & 0xFFFF) as f32 * 1e-6).to_le_bytes()),
        }
    }
    bytes
}

/// The writes to `resource` are done.
fn written(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: the pointer without a share of it; the resource
                // outlives the barrier.
                pResource: unsafe { std::mem::transmute_copy(resource) },
            }),
        },
    }
}

/// A texture of `desc` with a made-up picture, ready for NGX to read once
/// `list` has run; the picture's own memory goes to `keep` until then.
fn picture(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    keep: &mut Vec<ID3D12Resource>,
    desc: &D3D12_RESOURCE_DESC,
) -> ID3D12Resource {
    let to = make(device, D3D12_HEAP_TYPE_DEFAULT, desc, D3D12_RESOURCE_STATE_COPY_DEST);
    let mut place = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let (mut lines, mut line, mut total) = (0, 0, 0);
    // SAFETY: a description and out pointers that live for the call.
    unsafe {
        device.GetCopyableFootprints(desc, 0, 1, 0, Some(&mut place), Some(&mut lines), Some(&mut line), Some(&mut total));
    }
    let from = make(device, D3D12_HEAP_TYPE_UPLOAD, &buffer(total), D3D12_RESOURCE_STATE_GENERIC_READ);
    let texel = line as usize / desc.Width as usize;
    let noise = if desc.Width == 1 { 1.0f32.to_le_bytes().to_vec() } else { noise(desc.Format, desc.Width as usize + SHIFTS) };
    // SAFETY: `lines` lines of `line` bytes at the places the device gave in a
    // buffer of `total` bytes; `noise` has `SHIFTS` texels over a line.
    unsafe {
        let mut data = std::ptr::null_mut();
        from.Map(0, None, Some(&mut data)).unwrap();
        for y in 0..lines as usize {
            let at = y * 37 % SHIFTS * texel;
            let bytes = &noise[at..at + line as usize];
            let to = data.cast::<u8>().add(y * place.Footprint.RowPitch as usize);
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        }
        from.Unmap(0, None);
        let dst = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&to),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let src = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&from),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place },
        };
        list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
        list.ResourceBarrier(&[transition(&to, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)]);
    }
    keep.push(from);
    to
}

/// The lists of a case, sent to `queue` one after the other.
struct Sender<'a> {
    queue: &'a ID3D12CommandQueue,
    lists: [(ID3D12CommandAllocator, ID3D12GraphicsCommandList); AHEAD],
    fence: ID3D12Fence,
    /// Lists sent; the fence says how many are done.
    sent: u64,
}

impl<'a> Sender<'a> {
    fn new(device: &ID3D12Device, queue: &'a ID3D12CommandQueue) -> Self {
        // SAFETY: plain object creation.
        let lists = std::array::from_fn(|_| unsafe {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            list.Close().unwrap();
            (allocator, list)
        });
        // SAFETY: as above.
        let fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        Sender { queue, lists, fence, sent: 0 }
    }

    /// Sends a list of what `record` records.
    fn send(&mut self, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
        self.wait((self.sent + 1).saturating_sub(AHEAD as u64));
        let (allocator, list) = &self.lists[self.sent as usize % AHEAD];
        // SAFETY: the card is done with this pair; what is recorded lives
        // until its case has waited for the last list.
        unsafe {
            allocator.Reset().unwrap();
            list.Reset(allocator, None).unwrap();
            record(list);
            list.Close().unwrap();
            self.queue.ExecuteCommandLists(&[Some(list.clone().into())]);
            self.sent += 1;
            self.queue.Signal(&self.fence, self.sent).unwrap();
        }
    }

    /// Waits for the first `lists` lists.
    fn wait(&self, lists: u64) {
        // SAFETY: with no event the call returns once the fence is there.
        unsafe { self.fence.SetEventOnCompletion(lists, Default::default()) }.unwrap();
    }
}

fn take(device: &ID3D12Device, queue: &ID3D12CommandQueue, case: &Case) -> Taken {
    let ngx = Ngx { preset: case.preset, ..*ngx().expect("NGX") };
    let ctx = Context {
        flags: case.flags,
        max_render: case.render,
        max_upscale: case.output,
        feature: Mutex::new(None),
        refused: Mutex::new(None),
        fsr: None,
        xess: None,
        history: History::default(),
        rr: Mutex::new(RrSlot::default()),
        rr_made: AtomicBool::new(false),
        rr_last: Mutex::new((0, None)),
        #[cfg(feature = "dlss5-experimento")]
        nr: Mutex::new(None),
        restart: AtomicBool::new(false),
    };
    let auto = case.flags & FFX_AUTO_EXPOSURE != 0;
    let mut sender = Sender::new(device, queue);
    let mut keep = Vec::new();
    let mut made = None;
    sender.send(|list| {
        let depth = if case.depth == DXGI_FORMAT_R32G8X24_TYPELESS {
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL
        } else {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        };
        let inputs = [
            texture(case.render, case.color, TARGET),
            texture(case.render, case.depth, depth),
            texture(case.render, DXGI_FORMAT_R16G16_FLOAT, TARGET),
            texture([1, 1], DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS),
        ]
        .map(|desc| picture(device, list, &mut keep, &desc));
        let out = texture(case.output, case.out, case.out_flags);
        let out = make(device, D3D12_HEAP_TYPE_DEFAULT, &out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let _held = lock();
        let feature = make_feature(&ngx, &ctx, list.as_raw(), case.render, case.output, auto, None);
        made = Some((inputs, out, feature.unwrap_or_else(|| panic!("{}: no feature", case.name))));
    });
    sender.wait(sender.sent);
    drop(keep);
    let ran = driver_model();
    let (inputs, out, feature) = made.expect("the feature");
    let [color, depth, vectors, exposure] = &inputs;

    let calls = WARM + TIMED;
    let stamps: ID3D12QueryHeap = {
        let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2 * calls as u32, NodeMask: 0 };
        let mut heap = None;
        // SAFETY: a description and an out pointer that live for the call.
        unsafe { device.CreateQueryHeap(&desc, &mut heap) }.unwrap();
        heap.unwrap()
    };
    let fill = case.cold.then(|| [(); 2].map(|()| make(device, D3D12_HEAP_TYPE_DEFAULT, &buffer(FILL), D3D12_RESOURCE_STATE_COMMON)));
    let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
    for i in 0..calls {
        let evaluated = Evaluated {
            color: color.as_raw(),
            out: out.as_raw(),
            depth: depth.as_raw(),
            vectors: vectors.as_raw(),
            exposure: (!auto).then(|| exposure.as_raw()),
            jitter: [(i % 8) as f32 / 8.0 - 0.4375, (i % 3) as f32 / 3.0 - 0.3333],
            scale: [1.0, 1.0],
            render: case.render,
            frame_ms: 16.0,
            pre_exposure: 1.0,
        };
        // SAFETY: an open list; the textures are in the states NGX takes
        // them in, the feature and its map are alive, and nothing goes
        // before the card is done (waited for below).
        sender.send(|list| unsafe {
            if let Some([from, to]) = &fill {
                list.CopyBufferRegion(to, 0, from, 0, FILL);
                list.ResourceBarrier(&[transition(to, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)]);
            }
            list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * i as u32);
            let result = {
                let _held = lock();
                set_evaluation(&map, &evaluated, i == 0);
                (ngx.evaluate)(list.as_raw(), feature.handle as *const c_void, map.params, std::ptr::null())
            };
            assert!(succeeded(result), "{}: {result:#x}", case.name);
            list.ResourceBarrier(&[written(&out)]);
            list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * i as u32 + 1);
        });
    }
    let back = make(device, D3D12_HEAP_TYPE_READBACK, &buffer(16 * calls as u64), D3D12_RESOURCE_STATE_COPY_DEST);
    // SAFETY: a heap and a buffer of so many stamps.
    sender.send(|list| unsafe { list.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2 * calls as u32, &back, 0) });
    sender.wait(sender.sent);
    // SAFETY: the card wrote the buffer, and is done with it.
    let (times, hertz) = unsafe {
        device.GetDeviceRemovedReason().unwrap();
        let mut data = std::ptr::null_mut();
        back.Map(0, None, Some(&mut data)).unwrap();
        let times = std::slice::from_raw_parts(data.cast::<u64>(), 2 * calls).to_vec();
        back.Unmap(0, None);
        (times, queue.GetTimestampFrequency().unwrap() as f64)
    };
    let mut ms: Vec<f64> =
        times[2 * WARM..].chunks_exact(2).map(|t| t[1].saturating_sub(t[0]) as f64 / hertz * 1e3).collect();
    ms.sort_by(f64::total_cmp);
    Taken { low: ms[TIMED / 10], middle: ms[TIMED / 2], high: ms[TIMED - 1 - TIMED / 10], ran }
}

/// On the card: the title's call, and what each change to it costs or saves.
/// No list of it takes the card more than a few milliseconds.
#[test]
#[ignore = "requires an NVIDIA card and LARP_DLSS_PATH; no title"]
fn the_call_alone_on_the_card() {
    println!("{}", prepare().expect("DLSS"));
    let device = &crate::host::host().expect("the host's device").device;
    let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
    // SAFETY: plain object creation.
    let queue: ID3D12CommandQueue = unsafe { device.CreateCommandQueue(&desc) }.unwrap();
    // The card's clock comes up first.
    for _ in 0..3 {
        take(device, &queue, &TITLE);
    }
    let cases = cases();
    let mut taken: Vec<Vec<Taken>> = cases.iter().map(|_| Vec::new()).collect();
    // There and back, for what the card's heat changes on the way.
    for i in (0..cases.len()).chain((0..cases.len()).rev()) {
        taken[i].push(take(device, &queue, &cases[i]));
    }
    let middle = |of: &[Taken]| of.iter().map(|t| t.middle).sum::<f64>() / of.len() as f64;
    let title = middle(&taken[0]);
    println!("ms per call (against the title's) | there and back, 10% to 90% | sizes | preset that ran | what is changed");
    for (case, of) in cases.iter().zip(&taken) {
        let ms = middle(of);
        let each: Vec<String> = of.iter().map(|t| format!("{:.3} ({:.3} to {:.3})", t.middle, t.low, t.high)).collect();
        let ran = match &of[0].ran {
            Some(ran) => format!("{ran}, the driver's; asked: {}", preset_name(case.preset)),
            None => format!("{} as asked, or not said", preset_name(case.preset)),
        };
        let ([w, h], [out_w, out_h]) = (case.render, case.output);
        println!("{ms:.3} ({:+.3}) | {} | {w}x{h} to {out_w}x{out_h} | {ran} | {}", ms - title, each.join(", "), case.name);
    }
}

#[test]
fn the_cases_are_told_apart_and_the_noise_is_of_whole_texels() {
    let cases = cases();
    for (i, case) in cases.iter().enumerate() {
        assert!(cases[..i].iter().all(|other| other.name != case.name), "{}", case.name);
        assert!(case.render.iter().zip(case.output).all(|(render, output)| *render <= output), "{}", case.name);
    }
    // The title's own: Balanced, and what is asked of the feature as in its
    // frame.
    assert_eq!(perf_quality(TITLE.render[0] as f32 / TITLE.output[0] as f32), 1);
    assert_eq!(scaled_size(3840, 2160, 0.58, DLSS), (TITLE.render[0] as i32, TITLE.render[1] as i32));
    assert_eq!(TITLE.flags, 0x29);
    for (format, bytes) in [
        (DXGI_FORMAT_R16G16B16A16_FLOAT, 8),
        (DXGI_FORMAT_R16G16_FLOAT, 4),
        (DXGI_FORMAT_R11G11B10_FLOAT, 4),
        (DXGI_FORMAT_R32_FLOAT, 4),
        (DXGI_FORMAT_R32G8X24_TYPELESS, 4),
    ] {
        assert_eq!(noise(format, 5).len(), 5 * bytes, "{}", format.0);
    }
}
