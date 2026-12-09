use std::collections::HashMap;

use larp_shader::{ResourceType, RootType, UsedResource};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::*;
use crate::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, LAYOUT_UNORDERED_ACCESS, around, record_textures, state_layout};
use crate::object::This;

fn of(vars: &[(&str, &str)]) -> (Set, Vec<&'static str>) {
    let vars: HashMap<_, _> = vars.iter().copied().collect();
    let mut wrong = Vec::new();
    let set = Set::of(|n| vars.get(n).map(|v| v.to_string()), &mut wrong);
    (set, wrong)
}

#[test]
fn the_defaults_are_the_tuned_values() {
    let (set, wrong) = of(&[]);
    assert!(wrong.is_empty());
    assert_eq!(set, Set::default());
    assert_eq!((set.shade, set.fill, set.miss), ([1.0, 1.5], Some([0.25, 0.4]), Some([2.0, 0.0])));
    assert_eq!((set.rays, set.every, set.most, set.sides), (Some([1.0, 1.5]), 1, 4.0, [1.0, 0.0]));
    // The same, as the old engine's launcher wrote them.
    let written = [
        ("LARP_AMBIENT_SHADE", "1,1.5"),
        ("LARP_AMBIENT_FILL", "0.25,0.4"),
        ("LARP_AMBIENT_MISS", "2"),
        ("LARP_AMBIENT_RT", "found,1.5"),
        ("LARP_AMBIENT_EVERY", "1"),
    ];
    assert_eq!(of(&written), (Set::default(), Vec::new()));
}

#[test]
fn the_variables_are_taken_or_said_wrong() {
    let one = |name, text| {
        let (set, wrong) = of(&[(name, text)]);
        assert!(wrong.is_empty(), "{name}={text}");
        set
    };
    assert_eq!(one("LARP_AMBIENT_SHADE", "0.5").shade, [0.5, 1.5]);
    assert_eq!(one("LARP_AMBIENT_SHADE", "0").shade, [0.0, 1.5]);
    assert_eq!(one("LARP_AMBIENT_FILL", "off").fill, None);
    assert_eq!(one("LARP_AMBIENT_FILL", "0.3").fill, Some([0.3, 0.5]));
    assert_eq!(one("LARP_AMBIENT_MISS", "0").miss, None);
    assert_eq!(one("LARP_AMBIENT_MISS", "0.5,3").miss, Some([1.0, 3.0]));
    assert_eq!(one("LARP_AMBIENT_RT", "off").rays, None);
    assert_eq!(one("LARP_AMBIENT_RT", "0.5,2").rays, Some([0.5, 2.0]));
    // The floor found by the stand-in is not lowered to the most.
    assert_eq!(one("LARP_AMBIENT_RT", "found,0.5").rays, Some([1.0, 1.0]));
    assert_eq!(one("LARP_AMBIENT_EVERY", "40").every, 8);
    assert_eq!(one("LARP_AMBIENT_SIDES", "0").sides, [0.0, 0.0]);
    assert_eq!(one("LARP_AMBIENT_SIDES", "1,3").sides, [1.0, 1.0]);
    for (name, text) in [
        ("LARP_AMBIENT_SHADE", "much"),
        ("LARP_AMBIENT_FILL", "-1"),
        ("LARP_AMBIENT_FILL", "0.2,x"),
        ("LARP_AMBIENT_MISS", "NaN"),
        ("LARP_AMBIENT_RT", "2"),
        ("LARP_AMBIENT_RT", "found,0"),
        ("LARP_AMBIENT_EVERY", "-2"),
        ("LARP_AMBIENT_MOST", "inf"),
    ] {
        assert_eq!(of(&[(name, text)]), (Set::default(), vec![name]), "{name}={text}");
    }
}

#[test]
fn on_by_itself_only_without_the_rays() {
    let asked = |s: f32| s.to_bits();
    assert_eq!(in_effect(AUTO, false, true), Some((Form::StandIn, STRENGTH)));
    assert_eq!(in_effect(AUTO, true, true), Some((Form::Rays, STRENGTH)));
    assert_eq!(in_effect(asked(0.0), false, true), None);
    assert_eq!(in_effect(asked(1.0), false, false), Some((Form::StandIn, 1.0)));
    assert_eq!(in_effect(asked(1.0), true, true), Some((Form::Rays, 1.0)));
    assert_eq!(in_effect(asked(1.0), true, false), None);
    // The missed rays' sky is the title's only while the reflections meet things.
    assert!(holds_miss(Form::StandIn, false) && holds_miss(Form::Rays, true) && !holds_miss(Form::Rays, false));
}

#[test]
fn the_programs_by_their_names() {
    let named = |name: &str| role(format!("DXBC....{name}\0....").as_bytes());
    assert_eq!(named("indirect_diffuse_lightingCS_ScreenProbes_TemporalResolve_a911b49c_Wrapped"), Some(Role::Resolve));
    assert_eq!(named("tiled_lightingCS_CacheScreenSpaceRadiance_eed2fc35_Wrapped"), Some(Role::Radiance));
    assert_eq!(named("sr_tracingCS_RayMiss_de6b91a6_Wrapped"), Some(Role::Miss));
    assert_eq!(named("sr_tracingCS_RayMiss_Volumetrics_3c5d8c00_Wrapped"), None);
    assert_eq!(named("indirect_diffuse_lightingCS_ScreenProbe_RayMiss_80a88544_Wrapped"), None);
    assert_eq!(named("indirect_diffuse_lightingCS_ScreenProbes_TraceRays_RayBinning"), None);
    assert_eq!(role(b""), None);
    assert_eq!(role(b"CS_"), None);
    assert_eq!(role(b"CS_RCS_CacheScreenSpaceRadiance"), Some(Role::Radiance));
}

/// Every program of ours compiles, with nothing of the host's.
#[test]
fn the_passes_compile() {
    let rays = "\n#define RAYS_LEAST 1.0\n#define RAYS_MOST 1.5";
    let fill = "\n#define FILL_SHARE 0.25\n#define FILL_OPEN 0.4";
    for (part, entry) in [
        ("KEEP".to_owned(), s!("keep")),
        ("KEEP".to_owned(), s!("mean")),
        ("PLACE".to_owned(), s!("place")),
        ("GATHER".to_owned(), s!("gather")),
        ("RAISE".to_owned(), s!("raise")),
        (format!("RAISE{fill}"), s!("raise")),
        (format!("RAISE{fill}{rays}"), s!("raise")),
        ("SIDE".to_owned(), s!("bound_side")),
        ("SIDE\n#define SIDE_FLOAT".to_owned(), s!("bound_side")),
        ("SIDE\n#define SIDE_SCRUB".to_owned(), s!("bound_side")),
        ("SIDE\n#define SIDE_SCRUB\n#define SIDE_FLOAT".to_owned(), s!("bound_side")),
        ("MISS_CAP 2.0\n#define MISS_FLOOR 0.0".to_owned(), s!("bound_miss")),
    ] {
        assert!(crate::host::compile(&format!("#define {part}\n{SOURCE}"), entry, s!("cs_5_1")).is_ok(), "{part}");
    }
}

/// The title's programs, from the folder `LARP_AMBIENT_PROGRAMS` names (their
/// containers, as `*.cdxil`), use a view at every place looked at here.
#[test]
#[ignore = "reads the title's programs from LARP_AMBIENT_PROGRAMS"]
fn the_titles_programs_use_the_places() {
    use larp_shader::{Container, FourCC, HwStage};
    let folder = std::env::var("LARP_AMBIENT_PROGRAMS").expect("LARP_AMBIENT_PROGRAMS");
    let mut found = [0; 3];
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        let bytes = std::fs::read(file.path()).unwrap();
        let Some(role) = role(&bytes) else { continue };
        let name = file.file_name();
        let c = Container::parse(&bytes).unwrap();
        let programs = larp_shader::native_programs(c.part(FourCC::DXIL).unwrap().data).unwrap();
        let used = &programs.iter().find(|p| p.stage == HwStage::Cs).unwrap().used;
        let has = |kind, (slot, at): (u8, u32)| {
            used.iter().any(|u| u.kind == kind && u.root == RootType::Table && (u.slot, u.table_offset_dwords) == (slot, at))
        };
        let places: Vec<(bool, u32)> = match role {
            Role::Resolve => {
                let mut p = vec![(has(ResourceType::Uav, LIGHT), LIGHT.1), (has(ResourceType::Srv, DEPTH), DEPTH.1)];
                p.push((has(ResourceType::Uav, LIGHT_PACKED), LIGHT_PACKED.1));
                p.extend(SIDES.map(|s| (has(ResourceType::Uav, (LIGHT.0, s)), s)));
                p
            }
            Role::Radiance => vec![(has(ResourceType::Uav, RADIANCE), RADIANCE.1)],
            Role::Miss => vec![(has(ResourceType::Uav, MISS), MISS.1)],
        };
        println!("{role:?} {name:?}: {places:?}");
        found[role as usize] += 1;
        // (The first, and the depth: without them nothing runs.)
        assert!(places.iter().take(2).all(|p| p.0), "{name:?}");
    }
    assert!(found.iter().all(|&n| n > 0), "{found:?}");
}

// ----- On the card -----

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
fn luma(c: [f32; 3]) -> f32 {
    c.iter().zip(LUMA).map(|(c, l)| c * l).sum()
}
/// R9G9B9E5, as the format's specification has it.
fn packed(c: [f32; 3]) -> u32 {
    let top = c.into_iter().fold(0.0f32, f32::max).max(1e-9);
    let mut e = (top.log2().floor() as i32 + 16).clamp(0, 31);
    if (top * 2f32.powi(24 - e)).round() >= 512.0 {
        e += 1;
    }
    let m = c.map(|v| (v * 2f32.powi(24 - e)).round() as u32);
    m[0] | m[1] << 9 | m[2] << 18 | (e as u32) << 27
}
fn unpacked(v: u32) -> [f32; 3] {
    [v & 511, v >> 9 & 511, v >> 18 & 511].map(|m| m as f32 * 2f32.powi((v >> 27) as i32 - 24))
}
fn half(v: f32) -> u16 {
    if v.is_nan() {
        return 0x7e00;
    }
    if v < 6.2e-5 {
        return (v * 2f32.powi(24)).round() as u16;
    }
    (((v.to_bits() >> 23) - 112) << 10 | (v.to_bits() >> 13 & 0x3ff)) as u16
}
fn unhalf(v: u16) -> f32 {
    let (e, m) = (i32::from(v >> 10 & 31), f32::from(v & 0x3ff));
    if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
}
/// R11G11B10: halves without sign, cut to 6, 6 and 5 bits of mantissa.
fn r11(c: [f32; 3]) -> u32 {
    let [r, g, b] = c.map(|v| u32::from(half(v)));
    r >> 4 | (g >> 4) << 11 | (b >> 5) << 22
}
fn unr11(v: u32) -> [f32; 3] {
    [(v & 0x7ff) << 4, (v >> 11 & 0x7ff) << 4, (v >> 22) << 5].map(|h| unhalf(h as u16))
}
fn near(a: f32, b: f32, share: f32) -> bool {
    (a - b).abs() <= share * b.abs().max(1e-3)
}

/// A texture of the title's, made as the title makes one.
fn texture(size: [u32; 2], format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES) -> This {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut out: This = std::ptr::null_mut();
    let hr = crate::resource::create_committed(
        std::ptr::null_mut(),
        (&raw const heap).cast(),
        0,
        (&raw const desc).cast(),
        state.0 as u32,
        std::ptr::null(),
        &crate::resource::PAGEABLE_IIDS[0],
        &mut out,
    );
    assert!(hr == 0 && !out.is_null(), "{hr:#x}");
    out
}

fn host_of(this: This) -> &'static ID3D12Resource {
    crate::resource::host_resource(this).expect("a host copy")
}

/// Records the fill of `this`, in `layout`, with `texel(x, y)`'s bytes.
fn fill<const N: usize>(list: &HostList, this: This, layout: u32, texel: impl Fn(u32, u32) -> [u8; N]) {
    let device = &host().unwrap().device;
    let to = host_of(this);
    let mut place = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut total = 0;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
    unsafe {
        device.GetCopyableFootprints(&to.GetDesc(), 0, 1, 0, Some(&mut place), None, None, Some(&mut total));
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: total,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut buffer)
            .unwrap();
        let buffer = buffer.unwrap();
        let mut data = std::ptr::null_mut();
        buffer.Map(0, None, Some(&mut data)).unwrap();
        let f = place.Footprint;
        for y in 0..f.Height {
            let row = data.cast::<u8>().add((y * f.RowPitch) as usize);
            for x in 0..f.Width {
                row.add(x as usize * N).cast::<[u8; N]>().write_unaligned(texel(x, y));
            }
        }
        buffer.Unmap(0, None);
        let [there, back] = around(to, [0; 6], layout, ACCESS_COPY_DEST);
        record_textures(&list.list, &[there]);
        let dst = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(to),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let src = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place },
        };
        list.list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
        record_textures(&list.list, &[back]);
        list.keep(&buffer);
    }
}

type Read = (ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT);

fn read(list: &HostList, this: This) -> Read {
    let from = host_of(this);
    let [there, back] = around(from, [0; 6], LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_SOURCE);
    record_textures(&list.list, &[there]);
    let read = crate::capture::read_back(&host().unwrap().device, &list.list, from).unwrap();
    record_textures(&list.list, &[back]);
    read
}

fn texel<const N: usize>((buffer, place): &Read, x: u32, y: u32) -> [u8; N] {
    let mut data = std::ptr::null_mut();
    unsafe {
        buffer.Map(0, None, Some(&mut data)).unwrap();
        data.cast::<u8>().add((y * place.Footprint.RowPitch) as usize + x as usize * N).cast::<[u8; N]>().read_unaligned()
    }
}

fn floats(v: [f32; 4]) -> [u8; 8] {
    let h = v.map(half);
    let mut out = [0; 8];
    for (to, h) in out.chunks_mut(2).zip(h) {
        to.copy_from_slice(&h.to_le_bytes());
    }
    out
}
fn unfloats(v: [u8; 8]) -> [f32; 4] {
    std::array::from_fn(|i| unhalf(u16::from_le_bytes([v[2 * i], v[2 * i + 1]])))
}

/// The debug layer's errors since the last ask, if it is on
/// (`LARP_D3D12_DEBUG=1`, where Windows has it).
fn complaints() -> Option<Vec<String>> {
    let queue = host().unwrap().device.cast::<ID3D12InfoQueue>().ok()?;
    let mut out = Vec::new();
    unsafe {
        for i in 0..queue.GetNumStoredMessages() {
            let mut len = 0;
            let _ = queue.GetMessage(i, None, &mut len);
            let mut bytes = vec![0u64; len.div_ceil(8)];
            let message = bytes.as_mut_ptr().cast::<D3D12_MESSAGE>();
            if queue.GetMessage(i, Some(message), &mut len).is_ok()
                && matches!((*message).Severity, D3D12_MESSAGE_SEVERITY_CORRUPTION | D3D12_MESSAGE_SEVERITY_ERROR)
            {
                let text = std::slice::from_raw_parts((*message).pDescription, (*message).DescriptionByteLength);
                out.push(String::from_utf8_lossy(text).into_owned());
            }
        }
        queue.ClearStoredMessages();
    }
    Some(out)
}

/// The passes on this machine's card, on made-up textures of the title's
/// found through its tables as after its dispatches: what is dark is raised to
/// the estimate, what is far over it is bounded, what is between is kept, the
/// other lights follow the first, a crease is darker than open ground and not
/// black, the missed rays are held; then the form with the rays; then on the
/// compute queue. Prints the card's time.
#[test]
#[ignore = "requires a D3D12 card; no title"]
fn the_light_is_raised_and_bounded_on_the_card() {
    const SIZE: [u32; 2] = [2560, 1440];
    const HALF: [u32; 2] = [1280, 720];
    let host = host().expect("the host's device");
    let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let light = texture(SIZE, DXGI_FORMAT_R32_UINT, uav);
    let leaves = texture(SIZE, DXGI_FORMAT_R16G16B16A16_FLOAT, uav);
    let skin = texture(SIZE, DXGI_FORMAT_R11G11B10_FLOAT, uav);
    let unused = texture(SIZE, DXGI_FORMAT_R32_UINT, uav);
    let depth = texture(SIZE, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    let small = texture(HALF, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    let radiance = texture(HALF, DXGI_FORMAT_R11G11B10_FLOAT, uav);
    let sky = texture(HALF, DXGI_FORMAT_R11G11B10_FLOAT, uav);

    // The title's view heap, its first table at 0 (depth), its second at 64.
    let desc: [u32; 4] = [0, 4096, 1, 0];
    let (mut heap, mut padded): (This, [[u32; 4]; 3]) = (std::ptr::null_mut(), [[0; 4]; 3]);
    padded[0] = desc;
    let hr = crate::descriptor::create_heap(
        std::ptr::null_mut(),
        padded.as_ptr().cast(),
        &crate::resource::PAGEABLE_IIDS[0],
        &mut heap,
    );
    assert!(hr == 0 && !heap.is_null());
    let start = crate::descriptor::heap(heap).start_for_test();
    let tables = [start, start + 64 * 32];
    let srv = |this: This, (slot, at): (u8, u32)| {
        // R32_FLOAT, a 2D texture, the default mapping, all levels.
        let view: [u32; 10] = [41, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0];
        crate::descriptor::create_srv(std::ptr::null_mut(), this, &view, tables[usize::from(slot)] + u64::from(at) * 4);
    };
    let uav = |this: This, (slot, at): (u8, u32), format: DXGI_FORMAT| {
        let view: [u32; 10] = [format.0 as u32, 4, 0, 0, 0, 0, 0, 0, 0, 0];
        let at = tables[usize::from(slot)] + u64::from(at) * 4;
        crate::descriptor::create_uav(std::ptr::null_mut(), this, std::ptr::null_mut(), &view, at);
    };
    let used: Vec<UsedResource> = [(ResourceType::Srv, DEPTH), (ResourceType::Uav, LIGHT), (ResourceType::Uav, LIGHT_PACKED)]
        .into_iter()
        .chain([RADIANCE, MISS].map(|at| (ResourceType::Uav, at)))
        .chain(SIDES.map(|at| (ResourceType::Uav, (LIGHT.0, at))))
        .map(|(kind, (slot, at))| UsedResource {
            kind,
            root: RootType::Table,
            table_offset_dwords: at,
            lower_bound: 0,
            stride: 0,
            dwords: 8,
            user_data: 0,
            slot,
        })
        .collect();
    srv(depth, DEPTH);
    uav(light, LIGHT, DXGI_FORMAT_R32_UINT);
    // The packed place shows another texture: 152 and 160 are then not written.
    uav(unused, LIGHT_PACKED, DXGI_FORMAT_R32_UINT);
    uav(unused, (1, 152), DXGI_FORMAT_R32_UINT);
    uav(leaves, (1, 200), DXGI_FORMAT_R16G16B16A16_FLOAT);
    uav(leaves, (1, 192), DXGI_FORMAT_R16G16B16A16_FLOAT);
    uav(skin, (1, 168), DXGI_FORMAT_R11G11B10_FLOAT);
    uav(radiance, RADIANCE, DXGI_FORMAT_R11G11B10_FLOAT);
    uav(sky, MISS, DXGI_FORMAT_R11G11B10_FLOAT);

    let mut state = Box::<crate::draw::State>::default();
    state.set_heaps(&[heap]);
    state.set_table(true, 0, tables[0]);
    state.set_table(true, 1, tables[1]);
    let begin = |list: &HostList| {
        let heap = &crate::descriptor::heap(heap).host().unwrap().heap;
        unsafe { list.list.SetDescriptorHeaps(&[Some(heap.clone())]) };
        list.keep(heap);
    };
    let wall = |x: u32| x >= 2000;
    let fills = |list: &HostList| {
        // Ten metres away, with a box half a metre deep from column 2000 on.
        fill(list, depth, state_layout(0x40), |x, _| (0.1 / if wall(x) { 9.5f32 } else { 10.0 }).to_le_bytes());
        // Nothing; a block of other memory; what can be true.
        fill(list, light, LAYOUT_UNORDERED_ACCESS, |x, _| {
            packed(match x {
                0..512 => [0.0; 3],
                512..1024 => [300.0, 0.0, 300.0],
                1024..1536 => [2.6; 3],
                _ => [0.0; 3],
            })
            .to_le_bytes()
        });
        // Neon, no number, nothing.
        fill(list, leaves, LAYOUT_UNORDERED_ACCESS, |_, y| {
            floats(match y {
                0..400 => [90.0, 1.0, 90.0, 0.5],
                400..800 => [f32::NAN, 1.0, 1.0, 0.5],
                _ => [0.0, 0.0, 0.0, 0.5],
            })
        });
        fill(list, skin, LAYOUT_UNORDERED_ACCESS, |_, _| r11([0.5, 0.25, 0.25]).to_le_bytes());
        fill(list, unused, LAYOUT_UNORDERED_ACCESS, |_, _| 0xdead_beefu32.to_le_bytes());
        fill(list, radiance, LAYOUT_UNORDERED_ACCESS, |_, _| r11([1.0; 3]).to_le_bytes());
        // The sun in a quarter of the missed rays, a sky somewhat brighter than
        // what is seen in the next, a dim one in the rest.
        fill(list, sky, LAYOUT_UNORDERED_ACCESS, |x, _| {
            r11(match x {
                0..320 => [4000.0, 3000.0, 2000.0],
                320..640 => [2.0, 3.0, 6.0],
                _ => [0.5; 3],
            })
            .to_le_bytes()
        });
    };

    // No depth of the light's size: nothing is found, so nothing would run.
    {
        let list = host.new_list().unwrap();
        begin(&list);
        srv(small, DEPTH);
        assert!(state.ambient_views(&list, &used, Role::Resolve).is_none());
        srv(depth, DEPTH);
        // The light in another format: the same.
        uav(leaves, LIGHT, DXGI_FORMAT_R16G16B16A16_FLOAT);
        assert!(state.ambient_views(&list, &used, Role::Resolve).is_none());
        uav(light, LIGHT, DXGI_FORMAT_R32_UINT);
        assert!(state.ambient_views(&list, &[], Role::Resolve).is_none());
        list.close();
        host.execute(&[&list]);
    }

    assert_eq!(wanted(Role::Resolve), Some((Form::StandIn, STRENGTH)));
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !ready(Role::Radiance) {
        assert!(PASS.get().is_none() && std::time::Instant::now() < until, "the passes were not made");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!ready(Role::Resolve), "nothing is kept yet");

    let stamps: ID3D12QueryHeap = unsafe {
        let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 4, NodeMask: 0 };
        let mut heap = None;
        host.device.CreateQueryHeap(&desc, &mut heap).unwrap();
        heap.unwrap()
    };
    let buffer = || unsafe {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 32,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        host.device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made)
            .unwrap();
        made.unwrap()
    };
    // A queue of the test's own for each kind of list, waited for.
    let send = |list: &HostList, kind: D3D12_COMMAND_LIST_TYPE| -> f64 {
        list.close();
        unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() };
            let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&desc).unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.ExecuteCommandLists(&[Some(list.list.clone().into())]);
            queue.Signal(&fence, 1).unwrap();
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
            host.device.GetDeviceRemovedReason().unwrap();
            queue.GetTimestampFrequency().unwrap() as f64
        }
    };
    let all = |state: &mut crate::draw::State, list: &HostList, form: Form| {
        for (i, role) in [Role::Radiance, Role::Resolve, Role::Miss].into_iter().enumerate() {
            unsafe { list.list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, i as u32) };
            let views = state.ambient_views(list, &used, role).unwrap_or_else(|| panic!("{role:?}"));
            if role == Role::Resolve {
                // The leaves once, the skin; not the packed ones.
                assert_eq!(views.sides.map(|s| s.map(|s| s.1)), [Some(true), Some(true), None, None, None]);
            }
            assert!(after(list, role, (form, STRENGTH), &views), "{role:?}");
        }
        unsafe { list.list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 3) };
    };

    for (form, kind, alloc) in [
        (Form::StandIn, D3D12_COMMAND_LIST_TYPE_DIRECT, crate::allocators::DIRECT),
        (Form::Rays, D3D12_COMMAND_LIST_TYPE_DIRECT, crate::allocators::DIRECT),
        (Form::StandIn, D3D12_COMMAND_LIST_TYPE_COMPUTE, crate::allocators::COMPUTE),
    ] {
        // (The fills and the reads on the graphics queue, as the title's.)
        let list = host.new_list().unwrap();
        fills(&list);
        send(&list, D3D12_COMMAND_LIST_TYPE_DIRECT);
        let list = host.new_list_of(alloc).unwrap();
        begin(&list);
        all(&mut state, &list, form);
        send(&list, kind);
        let list = host.new_list().unwrap();
        let [light, leaves, skin, unused, sky] = [light, leaves, skin, unused, sky].map(|t| read(&list, t));
        send(&list, D3D12_COMMAND_LIST_TYPE_DIRECT);
        let lit = |x, y| unpacked(u32::from_le_bytes(texel(&light, x, y)));
        // The light around is 1 everywhere: the estimate is the strength.
        let found = STRENGTH;
        let (dark, block, real) = (lit(256, 700), lit(768, 700), lit(1280, 700));
        let (open, crease, at_wall) = (luma(lit(1700, 700)), luma(lit(1998, 700)), luma(lit(2300, 700)));
        println!("{form:?} on {kind:?}: dark {dark:?}, block {block:?}, real {real:?}, open {open}, crease {crease}, wall {at_wall}");
        assert!(near(luma(dark), found, 0.02) && near(open, found, 0.02) && near(at_wall, found, 0.05));
        // The colour is the constant's, warm and no hue of its own.
        assert!(dark[0] > dark[2] && dark[2] > 0.85 * dark[0]);
        // Beside the box the ground is darker, and never under the floor.
        assert!(crease < 0.9 * open && crease >= 0.98 * 0.25 * 0.4 * found, "{crease}");
        let leaf = |x, y| unfloats(texel(&leaves, x, y));
        match form {
            Form::StandIn => {
                assert!(near(luma(block), 4.0 * found, 0.02) && near(block[0], block[1], 0.05), "{block:?}");
                assert!(near(luma(real), 2.6, 0.02), "{real:?}");
                // As bright as the first light at most, of its colour; the
                // number that is none is gone; nothing stays nothing.
                let (neon, none, dark) = (leaf(256, 200), leaf(256, 600), leaf(256, 1000));
                assert!(near(luma([neon[0], neon[1], neon[2]]), found, 0.03) && near(neon[0], neon[1], 0.05), "{neon:?}");
                assert_eq!((neon[3], none, dark), (0.5, [0.0, 0.0, 0.0, 0.5], [0.0, 0.0, 0.0, 0.5]));
                let skin = unr11(u32::from_le_bytes(texel(&skin, 256, 700)));
                assert!(near(luma(skin), luma([0.5, 0.25, 0.25]), 0.06) && near(skin[0], skin[1], 0.06), "{skin:?}");
            }
            Form::Rays => {
                // Dimmed in its own colour; the other lights as the rays left
                // them but for what is no number.
                assert!(near(luma(block), 1.5 * found, 0.03) && block[1] == 0.0, "{block:?}");
                assert!(near(luma(real), 1.5 * found, 0.02), "{real:?}");
                assert_eq!((leaf(256, 200), leaf(256, 600)), ([90.0, 1.0, 90.0, 0.5], [0.0, 0.0, 0.0, 0.5]));
            }
        }
        // What is not this dispatch's is not touched.
        assert_eq!(u32::from_le_bytes(texel(&unused, 256, 700)), 0xdead_beef);
        let [sun, bright, dim] = [100, 500, 1000].map(|x| unr11(u32::from_le_bytes(texel(&sky, x, 300))));
        // Far above the bound: the mean of what is seen, in its colour.
        assert!(sun.iter().all(|c| near(*c, 1.0, 0.06)), "{sun:?}");
        // A little above it: held to it in its own colour.
        assert!(near(luma(bright), 2.0, 0.06) && bright[2] > bright[1] && bright[1] > bright[0], "{bright:?}");
        assert_eq!(dim, [0.5; 3]);
    }

    // The card's time, the middle of 41 lists of each form.
    for form in [Form::StandIn, Form::Rays] {
        let mut times: [Vec<f64>; 3] = Default::default();
        for _ in 0..41 {
            let list = host.new_list().unwrap();
            begin(&list);
            all(&mut state, &list, form);
            let back = buffer();
            unsafe { list.list.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, &back, 0) };
            let frequency = send(&list, D3D12_COMMAND_LIST_TYPE_DIRECT);
            let mut data = std::ptr::null_mut();
            let t = unsafe {
                back.Map(0, None, Some(&mut data)).unwrap();
                data.cast::<[u64; 4]>().read_unaligned()
            };
            for (i, times) in times.iter_mut().enumerate() {
                times.push((t[i + 1] - t[i]) as f64 / frequency * 1e6);
            }
        }
        let [kept, raised, missed] = times.map(|mut t| {
            t.sort_by(f64::total_cmp);
            t[t.len() / 2]
        });
        println!("{form:?} at {SIZE:?}, card time in microseconds: kept {kept:.0}, resolve {raised:.0}, miss {missed:.0}");
    }
    match complaints() {
        Some(said) => assert!(said.is_empty(), "the debug layer: {said:#?}"),
        None => println!("(without the debug layer)"),
    }
}
