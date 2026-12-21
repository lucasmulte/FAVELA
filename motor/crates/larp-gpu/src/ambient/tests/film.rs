//! The wide form (`LARP_SEMRT_BOUNCE`, `_SKY_TRACE`, `_STEADY`) on Windows'
//! software device, in scenes made of boxes, beside what the boxes themselves
//! say: the light of each point and what each mirror shows are worked out by
//! casting rays at all of the scene, also at what the picture does not show.

use super::*;

/// A box: two corners (x right, y up, z ahead, in metres of the world) and
/// the light its faces send.
#[derive(Clone, Copy)]
struct Solid([f32; 3], [f32; 3], f32);

struct Scene {
    solids: Vec<Solid>,
    /// The sky's light: its brightness; its colour is [`BLUE`].
    sky: f32,
}

const BLUE: [f32; 3] = [0.8, 1.0, 1.4];

/// What a ray meets: how far, the side's normal, the light it sends.
type Met = (f32, [f32; 3], f32);

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = dot3(a, a).sqrt().max(1e-9);
    a.map(|v| v / l)
}
fn along(a: [f32; 3], d: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + d[i] * t)
}

impl Scene {
    fn meet(&self, from: [f32; 3], d: [f32; 3]) -> Option<Met> {
        let mut best: Option<Met> = None;
        for Solid(low, high, light) in &self.solids {
            let (mut enter, mut leave, mut axis) = (0.0f32, f32::MAX, 3);
            for i in 0..3 {
                let (a, b) = ((low[i] - from[i]) / d[i], (high[i] - from[i]) / d[i]);
                if a.min(b) > enter {
                    (enter, axis) = (a.min(b), i);
                }
                leave = leave.min(a.max(b));
            }
            if axis < 3 && enter < leave && best.is_none_or(|b| enter < b.0) {
                let mut n = [0.0; 3];
                n[axis] = -d[axis].signum();
                best = Some((enter, n, *light));
            }
        }
        best
    }
    /// The light a surface at `p` facing `n` gets: the mean, by the cosine,
    /// over 1024 ways.
    fn truth(&self, p: [f32; 3], n: [f32; 3]) -> f32 {
        let side = unit(if n[1].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [-n[2], 0.0, n[0]] });
        let up = [n[1] * side[2] - n[2] * side[1], n[2] * side[0] - n[0] * side[2], n[0] * side[1] - n[1] * side[0]];
        let from = along(p, n, 0.01);
        let mut sum = 0.0;
        for i in 0..1024 {
            let (u, a) = ((i as f32 + 0.5) / 1024.0, i as f32 * 2.399_963);
            let (r, h) = (u.sqrt(), (1.0 - u).sqrt());
            let d: [f32; 3] = std::array::from_fn(|k| side[k] * r * a.cos() + up[k] * r * a.sin() + n[k] * h + 1e-7);
            sum += self.meet(from, d).map_or(if d[1] > 0.0 { self.sky } else { 0.0 }, |m| m.2);
        }
        sum / 1024.0
    }
    /// What the title leaves without rays: the whole sky's, on any side.
    fn title(&self, n: [f32; 3]) -> f32 {
        self.sky * (0.5 + 0.5 * n[1])
    }
}

/// Where the picture is taken from, and how.
#[derive(Clone, Copy)]
struct Eye {
    at: [f32; 3],
    yaw: f32,
    pitch: f32,
    half: f32,
}

impl Eye {
    /// Right, up, ahead.
    fn axes(&self) -> [[f32; 3]; 3] {
        let ((s, c), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        [[c, 0.0, -s], [-s * sp, cp, -c * sp], [s * cp, sp, c * cp]]
    }
    /// The way through a share of the picture, one ahead.
    fn way(&self, size: [u32; 2], u: f32, v: f32) -> [f32; 3] {
        let [r, up, a] = self.axes();
        let (x, y) = ((u * 2.0 - 1.0) * self.half * size[0] as f32 / size[1] as f32, (1.0 - v * 2.0) * self.half);
        std::array::from_fn(|i| r[i] * x + up[i] * y + a[i] + 1e-7)
    }
}

/// One frame's pictures, as the title's textures hold them.
#[derive(Clone)]
struct Frame {
    /// Metres ahead, 0 for the sky.
    far: Vec<f32>,
    light: Vec<[f32; 3]>,
    /// Half as wide and tall: the light seen, the sky each missed ray saw, the
    /// way its surface faces (the world, z up) and how far it is.
    seen: Vec<[f32; 3]>,
    sky: Vec<[f32; 3]>,
    faces: Vec<[f32; 3]>,
    ray_far: Vec<f32>,
    /// The constants' three rows.
    rows: [f32; 9],
}

/// `f` for each texel (its share of the picture), on all threads.
fn each<T: Send + Copy + Default>([w, h]: [u32; 2], f: impl Fn(f32, f32) -> T + Sync) -> Vec<T> {
    let mut out = vec![T::default(); (w * h) as usize];
    let rows = h.div_ceil(16);
    std::thread::scope(|s| {
        for (i, part) in out.chunks_mut((w * rows) as usize).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (j, to) in part.iter_mut().enumerate() {
                    let (x, y) = (j as u32 % w, i as u32 * rows + j as u32 / w);
                    *to = f((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                }
            });
        }
    });
    out
}

impl Scene {
    fn frame(&self, eye: &Eye, size: [u32; 2]) -> Frame {
        let half = size.map(|n| n / 2);
        let look = |u, v| self.meet(eye.at, eye.way(size, u, v));
        let [r, up, a] = eye.axes();
        let wide = eye.half * size[0] as f32 / size[1] as f32;
        // (The world's x, y, z of right, up, ahead: y and z change places.)
        let row = |i: usize| [r[i] * wide, up[i] * eye.half, a[i]];
        let rows = [row(0), row(2), row(1)].concat().try_into().unwrap();
        Frame {
            far: each(size, |u, v| look(u, v).map_or(0.0, |m| m.0)),
            light: each(size, |u, v| [look(u, v).map_or(0.0, |m| self.title(m.1)); 3]),
            seen: each(half, |u, v| [look(u, v).map_or(self.sky, |m| m.2); 3]),
            sky: each(half, |u, v| if look(u, v).is_some() { BLUE.map(|c| c * self.sky) } else { [0.0; 3] }),
            faces: each(half, |u, v| look(u, v).map_or([0.0, 0.0, 1.0], |m| [m.1[0], m.1[2], m.1[1]])),
            ray_far: each(half, |u, v| look(u, v).map_or(0.0, |m| m.0)),
            rows,
        }
    }
}

/// The title's packing of a ray's way: an octahedron's 12 bits by 12.
fn octahedron(n: [f32; 3]) -> u32 {
    let l = n.iter().map(|v| v.abs()).sum::<f32>();
    let [mut x, mut y, z] = n.map(|v| v / l);
    if z < 0.0 {
        (x, y) = ((1.0 - y.abs()) * 1f32.copysign(x), (1.0 - x.abs()) * 1f32.copysign(y));
    }
    let bits = |v: f32| ((v * 0.5 + 0.5) * 4095.0).round() as u32;
    bits(x) | bits(y) << 12 | 3 << 30
}

/// What was left of a frame: the light and the missed rays' sky.
struct Left {
    light: Vec<[f32; 3]>,
    sky: Vec<[f32; 3]>,
    said: Option<Said>,
    /// What the passes after the radiance, the missed rays (three runs) and
    /// the resolve took of the device, in milliseconds.
    took: [f32; 3],
}

/// Runs the passes over `frames` as the title's lists would. The depth is the
/// title's: an R32G8X24 texture, the near plane 0.15 m. `known`: whether the
/// rays' textures are found. The miss program runs three times a frame.
fn film(vars: &[(&str, &str)], size: [u32; 2], known: bool, frames: &mut dyn Iterator<Item = Frame>) -> Vec<Left> {
    film_on(false, vars, size, &|_| if known { Rayed::Known } else { Rayed::Unknown }, frames)
}

/// How a frame's missed rays are met.
#[derive(Clone, Copy, PartialEq)]
enum Rayed {
    /// Their program runs and what it read is found; or it is not found.
    Known,
    Unknown,
    /// Their program does not run.
    Not,
}

/// [`film`], on the machine's first card or on the software device, with how
/// each frame's missed rays are met.
fn film_on(card: bool, vars: &[(&str, &str)], size: [u32; 2], rayed: &dyn Fn(usize) -> Rayed, frames: &mut dyn Iterator<Item = Frame>) -> Vec<Left> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
    let (set, wrong) = of(vars);
    assert!(wrong.is_empty(), "{wrong:?}");
    let half = size.map(|n| n / 2);
    let mut all = Vec::new();
    // SAFETY: a device of the test's own with live resources, waited for.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
        let adapter: IDXGIAdapter1 = if card { factory.EnumAdapters1(0).unwrap() } else { factory.EnumWarpAdapter().unwrap() };
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).unwrap();
        let device = device.unwrap();
        let made = |kind, desc: &D3D12_RESOURCE_DESC, state| {
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let mut out: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut out).unwrap();
            out.unwrap()
        };
        let bytes = |size: u64, flags| D3D12_RESOURCE_DESC {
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
        let write = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let pass = make(
            &device,
            &set,
            |n| Some(made(D3D12_HEAP_TYPE_DEFAULT, &bytes(n, write), D3D12_RESOURCE_STATE_COMMON)),
            |n| {
                let heap = D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_CUSTOM,
                    CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                    MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                    ..Default::default()
                };
                let mut out: Option<ID3D12Resource> = None;
                let desc = bytes(n, write);
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut out).unwrap();
                let (out, mut data) = (out.unwrap(), std::ptr::null_mut());
                out.Map(0, None, Some(&mut data)).unwrap();
                Some((out, data.cast()))
            },
        )
        .unwrap();
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 8,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .unwrap();
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let cpu = |at: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + at * step };
        let gpu = |at: usize| D3D12_GPU_DESCRIPTOR_HANDLE { ptr: heap.GetGPUDescriptorHandleForHeapStart().ptr + (at * step) as u64 };
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut marks: Option<ID3D12QueryHeap> = None;
        let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 4, NodeMask: 0 };
        device.CreateQueryHeap(&desc, &mut marks).unwrap();
        let (marks, a_second) = (marks.unwrap(), queue.GetTimestampFrequency().unwrap() as f32);
        for (n, frame) in frames.enumerate() {
            let rayed = rayed(n);
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            let turn = |r: &ID3D12Resource, from, to| {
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
            };
            let mut kept = Vec::new();
            let footprint = |[w, h]: [u32; 2], format| D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: w, Height: h, Depth: 1, RowPitch: (w * 4).next_multiple_of(256) },
            };
            let whole = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(r),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let laid = |r: &ID3D12Resource, place| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(r),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place },
            };
            // A texture of one number a texel; the first plane of the depth's.
            let mut texture = |[w, h]: [u32; 2], format: DXGI_FORMAT, texels: &[u32]| {
                let deep = format == DXGI_FORMAT_R32G8X24_TYPELESS;
                let place = footprint([w, h], if deep { DXGI_FORMAT_R32_TYPELESS } else { format });
                let pitch = place.Footprint.RowPitch;
                let up = made(D3D12_HEAP_TYPE_UPLOAD, &bytes(u64::from(pitch * h), D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut data = std::ptr::null_mut();
                up.Map(0, None, Some(&mut data)).unwrap();
                for (y, row) in texels.chunks(w as usize).enumerate() {
                    std::ptr::copy_nonoverlapping(row.as_ptr(), data.cast::<u8>().add(y * pitch as usize).cast(), w as usize);
                }
                up.Unmap(0, None);
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(w),
                    Height: h,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: if deep { D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL } else { write },
                    ..Default::default()
                };
                let to = made(D3D12_HEAP_TYPE_DEFAULT, &desc, D3D12_RESOURCE_STATE_COPY_DEST);
                list.CopyTextureRegion(&whole(&to), 0, 0, 0, &laid(&up, place), None);
                kept.push(up);
                to
            };
            let packs = |v: &[[f32; 3]], f: fn([f32; 3]) -> u32| v.iter().map(|&c| f(c)).collect::<Vec<_>>();
            let depth: Vec<u32> = frame.far.iter().map(|z| if *z > 0.0 { (0.15 / z).to_bits() } else { 0 }).collect();
            let depth = texture(size, DXGI_FORMAT_R32G8X24_TYPELESS, &depth);
            let light = texture(size, DXGI_FORMAT_R32_UINT, &packs(&frame.light, packed));
            let seen = texture(half, DXGI_FORMAT_R11G11B10_FLOAT, &packs(&frame.seen, r11));
            let sky = texture(half, DXGI_FORMAT_R11G11B10_FLOAT, &packs(&frame.sky, r11));
            let ray = texture(half, DXGI_FORMAT_R32_UINT, &packs(&frame.faces, octahedron));
            let ray_far = texture(half, DXGI_FORMAT_R32_FLOAT, &frame.ray_far.iter().map(|v| v.to_bits()).collect::<Vec<_>>());
            // The constants, four bytes past the 16 a raw view begins on.
            let rows = made(D3D12_HEAP_TYPE_UPLOAD, &bytes(512, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut data = std::ptr::null_mut();
            rows.Map(0, None, Some(&mut data)).unwrap();
            data.cast::<u8>().add(256 + 4 + 16).cast::<[f32; 9]>().write_unaligned(frame.rows);
            let (to_read, to_write) = (D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            for (r, state) in [(&depth, to_read), (&ray, to_read), (&ray_far, to_read), (&light, to_write), (&seen, to_write), (&sky, to_write)] {
                turn(r, D3D12_RESOURCE_STATE_COPY_DEST, state);
            }
            let words: [u32; 10] = [21, 4, 5768, 0, 0, 1, 0, 0, 0, 0];
            let view = words.as_ptr().cast::<D3D12_SHADER_RESOURCE_VIEW_DESC>().read_unaligned();
            device.CreateShaderResourceView(&depth, Some(&view), cpu(0));
            for (at, r) in [(1, &light), (2, &seen), (3, &sky)] {
                device.CreateUnorderedAccessView(r, None::<&ID3D12Resource>, None, cpu(at));
            }
            device.CreateShaderResourceView(&ray, None, cpu(4));
            device.CreateShaderResourceView(&ray_far, None, cpu(5));
            let raw = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV { FirstElement: 64, NumElements: 64, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW },
                },
            };
            device.CreateShaderResourceView(&rows, Some(&raw), cpu(6));
            let level = set.semrt.unwrap().least;
            let rays = (rayed == Rayed::Known).then(|| Rays { ray: gpu(4), floats: false, far: gpu(5), rows: gpu(6), shift: 4 });
            list.EndQuery(&marks, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            let mut ran = 0;
            for (role, at, of) in [(Role::Radiance, 2, half), (Role::Miss, 3, half), (Role::Miss, 3, half), (Role::Miss, 3, half), (Role::Resolve, 1, size)] {
                let rays = rays.filter(|_| role == Role::Miss);
                let views = Views { image: gpu(at), depth: gpu(0), size: of, sides: [None; SIDES.len()], rays };
                if role != Role::Miss || rayed != Rayed::Not {
                    record(&list, &pass, &set, role, (Form::StandIn, level), n as u32, &views);
                }
                ran += 1;
                if let Some(mark) = [1, 4, 5].iter().position(|r| *r == ran) {
                    list.EndQuery(&marks, D3D12_QUERY_TYPE_TIMESTAMP, mark as u32 + 1);
                }
            }
            let times = made(D3D12_HEAP_TYPE_READBACK, &bytes(32, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST);
            list.ResolveQueryData(&marks, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, &times, 0);
            let back = |r: &ID3D12Resource, [w, h]: [u32; 2], format| {
                turn(r, to_write, D3D12_RESOURCE_STATE_COPY_SOURCE);
                let place = footprint([w, h], format);
                let size = u64::from(place.Footprint.RowPitch * h);
                let to = made(D3D12_HEAP_TYPE_READBACK, &bytes(size, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST);
                list.CopyTextureRegion(&laid(&to, place), 0, 0, 0, &whole(r), None);
                to
            };
            let (light_, sky_) = (back(&light, size, DXGI_FORMAT_R32_UINT), back(&sky, half, DXGI_FORMAT_R11G11B10_FLOAT));
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            queue.Signal(&fence, n as u64 + 1).unwrap();
            // (With no event the call itself waits.)
            fence.SetEventOnCompletion(n as u64 + 1, Default::default()).unwrap();
            device.GetDeviceRemovedReason().unwrap();
            let values = |r: &ID3D12Resource, [w, h]: [u32; 2], f: fn(u32) -> [f32; 3]| {
                let mut data = std::ptr::null_mut();
                r.Map(0, None, Some(&mut data)).unwrap();
                let pitch = (w * 4).next_multiple_of(256);
                (0..w * h).map(|i| f(data.cast::<u8>().add((i / w * pitch + i % w * 4) as usize).cast::<u32>().read())).collect()
            };
            let mut data = std::ptr::null_mut();
            times.Map(0, None, Some(&mut data)).unwrap();
            let t = data.cast::<[u64; 4]>().read();
            all.push(Left {
                took: std::array::from_fn(|i| t[i + 1].saturating_sub(t[i]) as f32 * 1000.0 / a_second),
                light: values(&light_, size, unpacked),
                sky: values(&sky_, half, unr11),
                said: pass.tell.as_ref().and_then(|t| t.read()),
            });
        }
    }
    all
}

// ----- Scenes -----

const EYE: Eye = Eye { at: [0.0, 1.6, 0.0], yaw: 0.0, pitch: 0.0, half: 0.577 };

/// The porch measured in the game: a floor, a roof a metre and a half over the
/// eye with a beam every 2.35 m, a wall on the right; the sunlit yard, a car
/// and trees on the left, the yard in the roof's shade beside it.
fn porch_scene() -> Scene {
    let mut solids = vec![
        Solid([-0.3, -0.2, -20.0], [1.6, 0.0, 40.0], 0.04),
        Solid([-1.6, -0.2, -20.0], [-0.3, -0.15, 40.0], 0.06),
        Solid([-200.0, -0.3, -100.0], [-1.6, -0.15, 200.0], 0.25),
        Solid([1.55, 0.0, -20.0], [9.0, 3.5, 40.0], 0.06),
        Solid([-0.85, 3.05, -20.0], [9.0, 3.4, 40.0], 0.02),
        Solid([-8.0, -0.15, 5.0], [-4.0, 1.1, 7.0], 0.05),
        Solid([-60.0, 0.0, 34.0], [-3.0, 8.0, 36.0], 0.12),
    ];
    solids.extend((0..18).map(|i| {
        let z = 2.7 + 2.35 * (i - 4) as f32;
        Solid([-0.31, 2.73, z], [1.55, 3.05, z + 0.15], 0.015)
    }));
    Scene { solids, sky: 0.25 }
}

/// A filling station: a canopy on two posts five metres up, a shop behind.
fn station_scene() -> Scene {
    Scene {
        solids: vec![
            Solid([-200.0, -0.2, -100.0], [200.0, 0.0, 200.0], 0.22),
            Solid([-7.0, 0.0, 6.0], [7.0, 0.01, 18.0], 0.05),
            Solid([-7.0, 5.0, 6.0], [7.0, 5.6, 18.0], 0.03),
            Solid([-4.0, 0.0, 11.5], [-3.6, 5.0, 12.0], 0.06),
            Solid([3.6, 0.0, 11.5], [4.0, 5.0, 12.0], 0.06),
            Solid([-9.0, 0.0, 26.0], [9.0, 4.0, 34.0], 0.09),
        ],
        sky: 0.3,
    }
}

/// A deck by the water: nothing overhead; a rail and a far shore.
fn deck_scene() -> Scene {
    Scene {
        solids: vec![
            Solid([-200.0, -2.0, -100.0], [200.0, -1.0, 300.0], 0.08),
            Solid([-3.0, -0.2, -10.0], [3.0, 0.0, 14.0], 0.2),
            Solid([-3.0, 0.9, -10.0], [-2.9, 1.0, 14.0], 0.1),
            Solid([3.5, -1.0, 8.0], [6.5, 2.6, 13.0], 0.15),
            Solid([-200.0, 0.0, 180.0], [200.0, 6.0, 190.0], 0.1),
        ],
        sky: 0.35,
    }
}

/// A road by night: a dim sky, a bridge over it, a wall beside it. (In units
/// a lit street has: the stand-in's own least, 0.02, is far under them.)
fn road_scene() -> Scene {
    Scene {
        solids: vec![
            Solid([-200.0, -0.2, -100.0], [200.0, 0.0, 200.0], 0.1),
            Solid([-60.0, 6.0, 14.0], [60.0, 7.5, 26.0], 0.03),
            Solid([7.0, 0.0, -20.0], [7.5, 2.0, 60.0], 0.15),
            Solid([-9.0, 0.0, 14.0], [-8.0, 6.0, 26.0], 0.08),
        ],
        sky: 0.15,
    }
}

/// A clearing in a wood: trunks and crowns of many leaves.
fn wood_scene() -> Scene {
    let mut solids = vec![Solid([-200.0, -0.2, -100.0], [200.0, 0.0, 200.0], 0.05)];
    let mut at = 1u32;
    let mut next = |from: f32, to: f32| {
        at = at.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        from + (to - from) * (at >> 8) as f32 / (1 << 24) as f32
    };
    for _ in 0..14 {
        let (x, z) = (next(-14.0, 14.0), next(7.0, 34.0));
        solids.push(Solid([x - 0.2, 0.0, z - 0.2], [x + 0.2, 5.0, z + 0.2], 0.03));
        for _ in 0..24 {
            let c = [x + next(-2.2, 2.2), next(3.0, 8.0), z + next(-2.2, 2.2)];
            solids.push(Solid(c.map(|v| v - 0.25), c.map(|v| v + 0.25), 0.06));
        }
    }
    Scene { solids, sky: 0.25 }
}

/// A room with a small window: the sky is a hundredth of the picture.
fn room_scene() -> Scene {
    Scene {
        solids: vec![
            Solid([-2.5, -0.2, -3.0], [2.5, 0.0, 5.0], 0.05),
            Solid([-2.5, 2.6, -3.0], [2.5, 2.8, 5.0], 0.04),
            Solid([-2.7, 0.0, -3.0], [-2.5, 2.6, 5.0], 0.05),
            Solid([2.5, 0.0, -3.0], [2.7, 2.6, 5.0], 0.05),
            Solid([-2.5, 0.0, 5.0], [0.4, 2.6, 5.2], 0.04),
            Solid([1.1, 0.0, 5.0], [2.5, 2.6, 5.2], 0.04),
            Solid([0.4, 0.0, 5.0], [1.1, 1.4, 5.2], 0.04),
            Solid([0.4, 2.0, 5.0], [1.1, 2.6, 5.2], 0.04),
            Solid([-2.5, 0.0, -3.2], [2.5, 2.6, -3.0], 0.05),
        ],
        sky: 0.5,
    }
}

const SMALL: [u32; 2] = [640, 360];
const V2: (&str, &str) = ("LARP_SEMRT_V2", "1");
/// What p22 ran as `D-junto`.
const BEFORE: [(&str, &str); 5] = [
    ("LARP_AMBIENT_DEPTH", "688"),
    ("LARP_AMBIENT_NEAR", "0.15"),
    ("LARP_SEMRT_ROOF", "1"),
    ("LARP_SEMRT_SKY_TINT", "1"),
    ("LARP_SEMRT_SKY_MISS", "8"),
];

/// Over points all over the picture, the mean of |log2| of the light left
/// against the truth, and the share of them over a stop and a half off.
/// Then the mean with its sign, of what faces up, aside and down.
fn error(scene: &Scene, eye: &Eye, size: [u32; 2], light: &[[f32; 3]]) -> (f32, f32, [f32; 3]) {
    let (mut sum, mut bad, mut n) = (0.0, 0.0, 0.0f32);
    let mut sides = [[0.0f32; 2]; 3];
    for (i, j) in (0..18).flat_map(|j| (0..32).map(move |i| (i, j))) {
        let (u, v) = ((i as f32 + 0.5) / 32.0, (j as f32 + 0.5) / 18.0);
        let way = eye.way(size, u, v);
        let Some((t, normal, _)) = scene.meet(eye.at, way) else { continue };
        let truth = scene.truth(along(eye.at, way, t), normal).max(0.05 * scene.sky);
        let at = (v * size[1] as f32) as u32 * size[0] + (u * size[0] as f32) as u32;
        let off = (luma(light[at as usize]).max(1e-6) / truth).log2();
        let side = &mut sides[(1.0 - normal[1]) as usize];
        *side = [side[0] + off, side[1] + 1.0];
        let off = off.abs();
        sum += off;
        bad += f32::from(off > 1.5);
        n += 1.0;
    }
    (sum / n, bad / n, sides.map(|s| s[0] / s[1].max(1.0)))
}

/// What `eye` shows after a look ahead: the sky seen then is remembered.
fn looks(eye: Eye, n: usize) -> Vec<Eye> {
    let mut all = vec![EYE; 2];
    all.extend(std::iter::repeat_n(eye, n));
    all
}

fn runs(scene: &Scene, eyes: &[Eye], vars: &[(&str, &str)], size: [u32; 2]) -> Vec<Left> {
    film(vars, size, true, &mut eyes.iter().map(|e| scene.frame(e, size)))
}

/// In every scene under the sky the light is nearer to what the scene gives
/// than it was, by eyes level, tilted and turned; nothing was fitted to one.
#[test]
fn the_light_is_nearer_to_the_truth_in_every_scene() {
    let scenes = [("porch", porch_scene()), ("station", station_scene()), ("deck", deck_scene()), ("road", road_scene()), ("wood", wood_scene())];
    for (name, scene) in scenes {
        for (how, eye) in [("level", EYE), ("down", Eye { pitch: -0.25, ..EYE }), ("turned", Eye { yaw: -0.5, pitch: 0.1, ..EYE })] {
            let eyes = looks(eye, 8);
            let [off, before, now] = [&[("LARP_AMBIENT_DEPTH", "688"), ("LARP_AMBIENT_NEAR", "0.15")][..], &BEFORE, &[V2]]
                .map(|vars| error(&scene, &eye, SMALL, &runs(&scene, &eyes, vars, SMALL).last().unwrap().light));
            println!("{name} {how}: off {off:.2?}, before {before:.2?}, now {now:.2?}");
            assert!(now.0 < 0.35 && now.0 < before.0 + 0.06 && now.1 <= before.1, "{name} {how}");
        }
    }
}

/// The missed rays' sky at each texel of a frame, against what the mirror
/// there would show: of those that would show no sky, the share that shows it
/// (over half as bright); of those that would, the share that does not.
fn mirrors(scene: &Scene, eye: &Eye, half: [u32; 2], sky: &[[f32; 3]], only: impl Fn([f32; 3], [f32; 3]) -> bool) -> (f32, f32, [usize; 2]) {
    let (mut wrong, mut none) = ([0.0; 2], [0.0f32; 2]);
    for (i, left) in sky.iter().enumerate() {
        let (x, y) = (i as u32 % half[0], i as u32 / half[0]);
        let way = eye.way(half, (x as f32 + 0.5) / half[0] as f32, (y as f32 + 0.5) / half[1] as f32);
        let Some((t, n, _)) = scene.meet(eye.at, way) else { continue };
        let p = along(eye.at, way, t);
        if !only(p, n) {
            continue;
        }
        let d = unit(way);
        let shown = along(d, n, -2.0 * dot3(d, n));
        let is_sky = scene.meet(along(p, n, 0.01), shown.map(|v| v + 1e-7)).is_none() && shown[1] > 0.0;
        let to = usize::from(is_sky);
        none[to] += 1.0;
        wrong[to] += f32::from((left[2] > 1.25 * left[0] && luma(*left) > 0.5 * scene.sky) != is_sky);
    }
    (wrong[0] / none[0].max(1.0), wrong[1] / none[1].max(1.0), none.map(|n| n as usize))
}

/// On the porch the door, its wall and the wet floor under the roof no longer
/// show the sky where a mirror there would show the roof, the yard or the
/// wall; the puddle in the yard still shows it, and the trees before it.
#[test]
fn the_sky_stands_only_in_the_mirrors_that_would_show_it() {
    let scene = porch_scene();
    let half = SMALL.map(|n| n / 2);
    let wall = |p: [f32; 3], n: [f32; 3]| n[0] < -0.5 && p[0] > 1.5 && p[2] < 12.0;
    let inside = |p: [f32; 3], n: [f32; 3]| n[1] > 0.5 && p[0] > -0.3 && p[1] > -0.1 && p[2] < 12.0;
    let yard = |p: [f32; 3], n: [f32; 3]| n[1] > 0.5 && p[0] < -1.6 && p[2] < 12.0;
    for (how, eye) in [("level", EYE), ("turned", Eye { yaw: 0.35, pitch: -0.15, ..EYE })] {
        let shown = |vars: &[(&str, &str)]| {
            let left = runs(&scene, &looks(eye, 6), vars, SMALL).pop().unwrap().sky;
            [mirrors(&scene, &eye, half, &left, wall), mirrors(&scene, &eye, half, &left, inside), mirrors(&scene, &eye, half, &left, yard)]
        };
        let (before, now) = (shown(&BEFORE), shown(&[V2]));
        println!("mirror {how}: wall, floor inside, yard (false sky, sky lost, texels of each): before {before:.2?}, now {now:.2?}");
        for i in 0..2 {
            assert!(before[i].0 > 0.9 && now[i].0 < 0.25, "{how} {i}: {now:?}");
        }
        assert!(now[2].0 < 0.3 && now[2].1 < 0.15, "{how}: {now:?}");
    }
    // Without the rays' textures the sky is bounded as before.
    let without = film(&[V2], SMALL, false, &mut (0..8).map(|_| scene.frame(&EYE, SMALL))).pop().unwrap().sky;
    assert!(mirrors(&scene, &EYE, half, &without, yard).1 < 0.05);
}

/// The eye walks and looks about: how far the light of places that stay in
/// view is, in a frame, from half way between those before and after it
/// (stops, the mean and the worst hundredth: what flickers), and how much it
/// changes in a frame (what drifts). In truth neither is anything.
#[test]
fn the_light_stays_while_the_eye_walks() {
    for (name, scene) in [("porch", porch_scene()), ("station", station_scene()), ("wood", wood_scene())] {
        let eyes: Vec<Eye> = (0..40)
            .map(|i| {
                let t = i as f32 / 60.0;
                Eye { at: [0.0, 1.6 + 0.03 * (t * 12.0).sin(), 1.5 * t], yaw: 0.15 * (t * 3.0).sin(), ..EYE }
            })
            .collect();
        // Places of the world: those the last frame shows, by a grid.
        let places: Vec<[f32; 3]> = (0..36 * 20)
            .filter_map(|i| {
                let (u, v) = (((i % 36) as f32 + 0.5) / 36.0, ((i / 36) as f32 + 0.5) / 20.0);
                let way = eyes[39].way(SMALL, u, v);
                let t = scene.meet(eyes[39].at, way).filter(|m| m.0 < 40.0)?.0;
                Some(along(eyes[39].at, way, t))
            })
            .collect();
        let at = |eye: &Eye, p: [f32; 3]| -> Option<usize> {
            let d: [f32; 3] = std::array::from_fn(|i| p[i] - eye.at[i]);
            let [x, y, z] = eye.axes().map(|a| dot3(a, d));
            let (u, v) = (x / (z * eye.half * 16.0 / 9.0) * 0.5 + 0.5, 0.5 - y / (z * eye.half) * 0.5);
            let seen = scene.meet(eye.at, d.map(|v| v + 1e-7)).is_some_and(|m| m.0 > 0.99);
            let inside = z > 0.1 && (0.02..0.98).contains(&u) && (0.02..0.98).contains(&v);
            (seen && inside).then(|| (v * SMALL[1] as f32) as usize * SMALL[0] as usize + (u * SMALL[0] as f32) as usize)
        };
        let moves = |vars: &[(&str, &str)]| {
            let left = runs(&scene, &eyes, vars, SMALL);
            let (mut all, mut drift) = (Vec::new(), 0.0);
            for i in 12..39 {
                for p in &places {
                    // (The mean of a small square: the creases are noisy, as
                    // they were.)
                    let lit = |i: usize| {
                        let t = at(&eyes[i], *p)?;
                        let w = SMALL[0] as usize;
                        let square = (0..25).map(|k| luma(left[i].light[(t + k % 5 + k / 5 * w).saturating_sub(2 * w + 2)]));
                        Some((square.sum::<f32>() / 25.0).max(1e-4).log2())
                    };
                    if let (Some(a), Some(b), Some(c)) = (lit(i - 1), lit(i), lit(i + 1)) {
                        all.push((b - 0.5 * (a + c)).abs());
                        drift += (c - a).abs() * 0.5;
                    }
                }
            }
            all.sort_by(f32::total_cmp);
            let n = all.len() as f32;
            (all.iter().sum::<f32>() / n, all[all.len() * 99 / 100], drift / n)
        };
        let (before, loose, now) = (moves(&BEFORE), moves(&[V2, ("LARP_SEMRT_STEADY", "0")]), moves(&[V2]));
        println!("walk {name}: before {before:.4?}, not smoothed {loose:.4?}, now {now:.4?}");
        assert!(now.0 < 1.1 * before.0 && now.0 < loose.0 && now.1 < loose.1, "{name}");
    }
}

/// The beams are alike, the corridor's end is under its roof, and
/// `LARP_SEMRT_ROOF` has a range: what p22 found wrong.
#[test]
fn the_porchs_beams_are_alike_and_its_end_is_covered() {
    let scene = porch_scene();
    let eyes = [EYE; 10];
    // A place of the world's light.
    let lit = |left: &Left, p: [f32; 3]| {
        let z = p[2] - EYE.at[2];
        let (u, v) = (p[0] / (z * EYE.half * 16.0 / 9.0) * 0.5 + 0.5, 0.5 - (p[1] - 1.6) / (z * EYE.half) * 0.5);
        luma(left.light[(v * SMALL[1] as f32) as usize * SMALL[0] as usize + (u * SMALL[0] as f32) as usize])
    };
    let beams = |left: &Left| (0..5).map(|i| lit(left, [0.5, 2.8, 2.7 + 2.35 * i as f32])).collect::<Vec<_>>();
    let end = |left: &Left| lit(left, [0.2, 3.05, 22.0]);
    let floor = |left: &Left| lit(left, [0.6, 0.0, 4.0]);
    let [before, now, half_, none] = [
        BEFORE.to_vec(),
        vec![V2],
        vec![V2, ("LARP_SEMRT_ROOF", "0.5")],
        vec![V2, ("LARP_SEMRT_ROOF", "0")],
    ]
    .map(|vars| runs(&scene, &eyes, &vars, SMALL).pop().unwrap());
    let spread = |b: &[f32]| b.iter().copied().fold(0.0, f32::max) / b.iter().copied().fold(f32::MAX, f32::min);
    let truth: Vec<f32> = (0..5).map(|i| scene.truth([0.5, 2.8, 2.69 + 2.35 * i as f32], [0.0, 0.0, -1.0])).collect();
    let under = [([0.2, 3.04, 22.0], [0.0, -1.0, 0.0]), ([0.6, 0.0, 4.0], [0.0, 1.0, 0.0])].map(|(p, n)| scene.truth(p, n));
    println!("porch in truth: beams {truth:.3?}, end and floor {under:.3?}");
    for (name, left) in [("before", &before), ("now", &now), ("half", &half_), ("no roof", &none)] {
        println!("porch {name}: beams {:.3?} ({:.2}), end {:.3}, floor {:.3}", beams(left), spread(&beams(left)), end(left), floor(left));
    }
    // (Each beside the truth: the first ones' other light comes from behind
    // the eye, which no picture shows.)
    assert!(beams(&now).iter().zip(&truth).all(|(l, t)| (l / t).log2().abs() < 0.9));
    assert!(beams(&now).windows(2).all(|b| spread(b) < 1.5), "none much darker than the next");
    assert!(floor(&now) < 0.85 * floor(&half_) && floor(&half_) < 0.85 * floor(&none), "the roof's strength counts");
    assert!(end(&now) < 2.0 * scene.truth([0.2, 3.05, 22.0], [0.0, -1.0, 0.0]).max(0.02));
}

/// A room that shows next to no sky is as it was with the right depth alone,
/// its window's sky bounded as it was too.
#[test]
fn a_room_stays_as_it_was() {
    let scene = room_scene();
    let eyes = [EYE; 6];
    let was = [("LARP_AMBIENT_DEPTH", "688"), ("LARP_AMBIENT_NEAR", "0.15"), ("LARP_AMBIENT_HALF", "0.577")];
    let [a, b] = [&was[..], &[V2, was[2]]].map(|vars| runs(&scene, &eyes, vars, SMALL).pop().unwrap());
    let off = |a: &[[f32; 3]], b: &[[f32; 3]]| a.iter().zip(b).flat_map(|(a, b)| (0..3).map(move |i| (a[i] - b[i]).abs())).fold(0.0, f32::max);
    println!("room: light {} and sky {} apart at most", off(&a.light, &b.light), off(&a.sky, &b.sky));
    assert!(off(&a.light, &b.light) < 0.01 && off(&a.sky, &b.sky) < 0.01);
}

/// A room with nothing open: a lamp on a table is all that is bright.
fn shut_scene() -> Scene {
    let mut solids = room_scene().solids;
    solids.push(Solid([0.4, 1.4, 5.0], [1.1, 2.0, 5.2], 0.04));
    solids.push(Solid([-1.6, 0.8, 3.6], [-1.3, 1.1, 3.9], 1.0));
    Scene { solids, sky: 0.5 }
}

/// The same room with one wall mostly glass.
fn glass_scene() -> Scene {
    let mut solids = room_scene().solids;
    solids.drain(4..8);
    solids.push(Solid([-2.5, 0.0, 5.0], [2.5, 0.8, 5.2], 0.04));
    solids.push(Solid([-200.0, -0.2, 5.2], [200.0, -0.1, 200.0], 0.25));
    Scene { solids, sky: 0.5 }
}

/// A lane between two houses, the sky a strip far over it.
fn lane_scene() -> Scene {
    Scene {
        solids: vec![
            Solid([-200.0, -0.2, -100.0], [200.0, 0.0, 200.0], 0.05),
            Solid([-8.0, 0.0, -20.0], [-1.6, 6.0, 30.0], 0.08),
            Solid([1.6, 0.0, -20.0], [8.0, 7.0, 30.0], 0.06),
        ],
        sky: 0.4,
    }
}

/// An open garage looked out of: a low roof all over, a bright yard ahead.
fn garage_scene() -> Scene {
    Scene {
        solids: vec![
            Solid([-200.0, -0.2, -100.0], [200.0, 0.0, 200.0], 0.2),
            Solid([-3.5, 0.0, -5.0], [3.5, 0.01, 6.0], 0.04),
            Solid([-3.5, 2.6, -5.0], [3.5, 2.9, 6.0], 0.02),
            Solid([-3.7, 0.0, -5.0], [-3.5, 2.6, 6.0], 0.05),
            Solid([3.5, 0.0, -5.0], [3.7, 2.6, 6.0], 0.05),
            Solid([-3.5, 0.0, -5.2], [3.5, 2.6, -5.0], 0.03),
            Solid([-60.0, 0.0, 40.0], [60.0, 5.0, 42.0], 0.12),
        ],
        sky: 0.3,
    }
}

/// Scenes the form was not made with (the review's), and rooms: one entered
/// from the yard, whose sky is still remembered, is neither black nor lit by
/// it (it is under half as bright as it was tuned until the sky is let go).
#[test]
fn scenes_it_was_not_made_with() {
    let alone = [("LARP_AMBIENT_DEPTH", "688"), ("LARP_AMBIENT_NEAR", "0.15"), ("LARP_AMBIENT_HALF", "0.577")];
    let yard = deck_scene().frame(&EYE, SMALL);
    for (name, scene) in [("shut", shut_scene()), ("small window", room_scene()), ("glass", glass_scene()), ("lane", lane_scene()), ("garage", garage_scene())] {
        for (how, eye) in [("ahead", EYE), ("aside", Eye { yaw: 1.1, pitch: -0.1, ..EYE })] {
            let after = |before: usize, vars: &[(&str, &str)]| {
                let mut frames = (0..before).map(|_| yard.clone()).chain((0..10).map(|_| scene.frame(&eye, SMALL)));
                let left = film(vars, SMALL, true, &mut frames).pop().unwrap().light;
                let mean = left.iter().map(|c| luma(*c)).sum::<f32>() / left.len() as f32;
                (error(&scene, &eye, SMALL, &left), mean)
            };
            let [tuned, depth, before, now] = [&[][..], &alone, &BEFORE, &[V2]].map(|vars| after(0, vars));
            let entered = after(3, &[V2]);
            println!("unseen {name} {how}: tuned {tuned:.2?}, depth {depth:.2?}, before {before:.2?}, now {now:.2?}, from the yard {entered:.2?}");
            // (A lane's walls come out a stop bright: the picture does not
            // show how high the one across from them goes.)
            assert!(now.0.0 < tuned.0.0 + 0.1, "{name} {how}");
            assert!((0.35..1.4).contains(&(entered.1 / tuned.1)), "{name} {how}");
        }
    }
}

/// How long the sky is remembered with none in view.
#[test]
fn a_room_is_told_from_a_look_at_a_wall() {
    let (yard, room) = (deck_scene().frame(&EYE, SMALL), shut_scene().frame(&EYE, SMALL));
    let mut frames = std::iter::repeat_n(yard, 3).chain(std::iter::repeat_n(room, 62));
    let said = film(&[V2, ("LARP_AMBIENT_TELL", "1")], SMALL, true, &mut frames).pop().unwrap().said.unwrap();
    println!("outdoors after a second in a room: {said:?}");
    assert!(said.run == 64 && said.outdoors < 0.96, "{said:?}");
}

/// The camera is the frame's or none: once the missed rays' program no longer
/// runs, the last one it gave is not taken for an eye that has turned since.
#[test]
fn a_camera_no_longer_given_is_let_go() {
    let frame = porch_scene().frame(&EYE, SMALL);
    let vars = [V2, ("LARP_AMBIENT_TELL", "1")];
    let half = |last: usize| {
        let rayed = move |n| if n <= last { Rayed::Known } else { Rayed::Not };
        film_on(false, &vars, SMALL, &rayed, &mut std::iter::repeat_n(frame.clone(), 9)).pop().unwrap().said.unwrap().half
    };
    assert!(near(half(8), 0.577, 0.001) && half(4) == 0.0);
}

/// What the passes take of the machine's card at the game's size.
#[test]
#[ignore = "requires a D3D12 card; no title"]
fn the_cost_on_the_card() {
    let frame = porch_scene().frame(&EYE, [2224, 1248]);
    for (name, vars) in [("off", vec![]), ("before", BEFORE.to_vec()), ("v2", vec![V2]), ("v2, not followed", vec![V2, ("LARP_SEMRT_SKY_TRACE", "0")])] {
        let left = film_on(true, &vars, [2224, 1248], &|_| Rayed::Known, &mut std::iter::repeat_n(frame.clone(), 24));
        let took: [f32; 3] = std::array::from_fn(|i| {
            let mut all: Vec<f32> = left[8..].iter().map(|l| l.took[i]).collect();
            all.sort_by(f32::total_cmp);
            all[all.len() / 2]
        });
        println!("card {name}: kept, missed (three runs), resolve {took:.3?} ms, in all {:.3}", took.iter().sum::<f32>());
    }
}

/// As the game has it: 2224x1248. What is told knows the camera.
#[test]
fn the_camera_is_read_from_the_rays_constants() {
    let eye = Eye { yaw: 0.8, pitch: -0.2, half: 0.41, ..EYE };
    let scene = porch_scene();
    let vars = [V2, ("LARP_AMBIENT_TELL", "1")];
    let mut frames = (0..9).map(|_| scene.frame(&eye, [2224, 1248]));
    let left = film(&vars, [2224, 1248], true, &mut frames);
    let said = left.last().unwrap().said.unwrap();
    println!("photo of the game's size: {said:?}, error {:.2?}", error(&scene, &eye, [2224, 1248], &left.last().unwrap().light));
    assert!(near(said.half, 0.41, 0.001) && said.run == 8 && !said.blind());
    let without = film(&vars, SMALL, false, &mut (0..9).map(|_| scene.frame(&EYE, SMALL)));
    let said = without.last().unwrap().said.unwrap();
    assert!(said.half == 0.0 && said.covered > 0.3, "{said:?}");
}

/// A picture from files, for the tools (`LARP_AMBIENT_SCENE`: a folder with
/// `size.txt` and the raw 32-bit floats of the rest; the light and the sky
/// left are written beside them).
#[test]
#[ignore = "reads a picture from LARP_AMBIENT_SCENE"]
fn a_picture_from_files() {
    let folder = std::path::PathBuf::from(std::env::var("LARP_AMBIENT_SCENE").expect("LARP_AMBIENT_SCENE"));
    let floats = |name: &str| -> Vec<f32> {
        std::fs::read(folder.join(name)).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    };
    let threes = |name: &str| floats(name).chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>();
    let size: Vec<u32> = std::fs::read_to_string(folder.join("size.txt")).unwrap().split_whitespace().map(|n| n.parse().unwrap()).collect();
    let frame = || Frame {
        far: floats("far"),
        light: threes("light"),
        seen: threes("seen"),
        sky: threes("sky"),
        faces: threes("faces"),
        ray_far: floats("ray_far"),
        rows: floats("rows").try_into().unwrap(),
    };
    for (arm, vars) in [("off", vec![]), ("before", BEFORE.to_vec()), ("v2", vec![V2])] {
        let left = film(&vars, [size[0], size[1]], true, &mut (0..12).map(|_| frame())).pop().unwrap();
        for (what, of) in [("light", &left.light), ("sky", &left.sky)] {
            let bytes: Vec<u8> = of.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(folder.join(format!("{arm}-{what}")), bytes).unwrap();
        }
    }
}
