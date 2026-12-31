use tequila_overlay::overlay::favela_f9::{example, example_slots};

/// `FAVELA_F9_FOTOS=<folder>`: the three panels go there too, to be looked at.
fn keep(name: &str, size: [u32; 2], texels: &[[u8; 4]]) {
    let Some(to) = std::env::var_os("FAVELA_F9_FOTOS") else { return };
    // (Over a grey street, as a picture any program opens.)
    let mut out = format!("P6\n{} {}\n255\n", size[0], size[1]).into_bytes();
    out.extend(texels.iter().flat_map(|p| [0, 1, 2].map(|n| p[n].saturating_add((120 * (255 - u32::from(p[3])) / 255) as u8))));
    std::fs::write(std::path::Path::new(&to).join(format!("{name}.ppm")), out).unwrap();
}

#[test]
fn the_panel_has_the_favelas_rows_in_their_order() {
    let (size, texels, words) = example(2, 1.0);
    keep("super", size, &texels);
    assert_eq!(texels.len(), (size[0] * size[1]) as usize);
    // Premultiplied: no colour over its cover.
    assert!(texels.iter().all(|[r, g, b, a]| r <= a && g <= a && b <= a));
    let order = ["FAVELA", "0.7.0", "109", "(36)", "27.6 ms", "Preset", "Ray tracing", "Generation", "dynamic, 3x  DLSS", "Picture", "2224x1248 \u{2192} 3840x2160", "Upscaler", "DLSS Balanced", "Ray Reconstruction", "12 s, longest", "1% low", "0.1% low", "longest", "stutters, 12 s", "Limit", "CPU", "GPU", "RAM", "VRAM", "15.0 / 21.0 / 22.0 GB", "shared", "shaders", "ready"];
    let mut from = 0;
    for wanted in order {
        from += 1 + words[from..].iter().position(|w| w == wanted).unwrap_or_else(|| panic!("{wanted}: {words:?}"));
    }
    assert!(!words.iter().any(|w| w.to_lowercase().contains("tequila")));
    // The plate has round corners and is whole inside.
    assert!(texels[0][3] < 40 && texels[(size[0] * (size[1] / 2) + size[0] / 2) as usize][3] == 255);
}

#[test]
fn the_smaller_ones_say_less_and_the_smallest_has_no_plate() {
    let (small, texels, words) = example(1, 1.0);
    keep("detalhado", small, &texels);
    assert_eq!(words.iter().filter(|w| ["1% low", "GPU", "CPU"].contains(&w.as_str())).count(), 3);
    let (least, texels, words) = example(0, 1.0);
    keep("simples", least, &texels);
    assert_eq!(words, ["109", "(36)"]);
    assert!(least[0] < small[0] && least[1] < small[1]);
    let bare = texels.iter().filter(|p| p[3] == 0).count();
    assert!(bare * 3 > texels.len(), "{bare} of {}", texels.len());
    assert!(texels.iter().any(|p| p[3] > 200 && p[0] > 180), "no letters");
}

#[test]
fn a_long_frame_is_in_every_slot_it_went_through() {
    let slots = example_slots(&[&[20.0f32; 595][..], &[250.0]].concat());
    assert_eq!(slots.len(), 120);
    assert!(slots.iter().filter(|&&ms| ms == 250.0).count() >= 2);
    assert!(slots.iter().take(110).all(|&ms| ms == 20.0));
    assert!(example_slots(&[]).iter().all(|&ms| ms == 0.0));
}
