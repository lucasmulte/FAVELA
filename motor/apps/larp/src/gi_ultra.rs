//! Global illumination ultra (the title's quality 3), made usable: its row of the ray-tracing
//! quality table, as shipped on both consoles, has three empty ranges.
//!
//! The table (title+0x6B4D760, `.data`) holds four rows of 0x100 bytes by the global illumination
//! quality, low to ultra. At +0x80, +0x90 and +0xA0 of a row are three ranges (f32 x 4 each: start,
//! end, then two more) that `sr_init_reset` copies into the reflections' live globals at every frame
//! reset; the reflections' constants take 1 / (end - start) of each. The ultra row has [1, 1, 1, 1]
//! in all three (the PS5's eboot carries the same row, byte for byte), so at ultra those constants
//! are a division by zero. Low has [0.5, 1, 0.5, 0.5], medium [0.75, 1, 0.75, 0.75], high
//! [0, 0.25, 0, 0]; the title's own setting is medium. sov87's larp-rt-ultra (GPL-3.0-or-later)
//! guarded the same row with medium's ranges; so does this, once, before the title runs, so every
//! reset copies finite ranges (the live ones included, ultra chosen at the start or later).
//!
//! The rest of the row is left as it is. Its other half of the fix is the water reflections'
//! temporal resolve, which at ultra's full-resolution trace was dispatched from an empty record
//! (`larp_gpu` `draw.rs`, `sr_water_resolve_back`).
//!
//! FAVELA (2026-12-18, fase2-gi-fundo): a full-row audit of the shipped image (all 0x100 bytes
//! of all four rows, dumped from the title at this table) found two more range-shaped fields
//! degenerate only in the ultra row: at +0x60 and +0x70 every other row carries an
//! `[a, b, a, a]` range (low/medium +0x60 `[0.5, 1, 0.5, 0.5]`, high `[1, 2, 1, 1]`; +0x70
//! `[0.25, 0.75, 0.25, 0.25]` / high `[0.5, 0.75, 0.5, 0.5]`), while ultra has `[1, 1, 1, 1]`
//! in both - the same end == start shape as the three known ranges. Whether the title reads
//! +0x60/+0x70 as ranges (with a `1 / (end - start)`) is NOT proven, so they were at first
//! guarded only with `LARP_GI_ULTRA_FIX_WIDE=1`, byte-verified the same way, to medium's
//! values; the three proven ranges above stay guarded unconditionally, exactly as before.
//!
//! FAVELA (2026-12-18, test build 0.6.22): the motel bench proof (fase 2, H2) showed the
//! wide guard removes all of the ultra speckle's strong component (9 strong frames to 0,
//! max 2.35 to 0.59/Mpx) at no measured cost, and the owner approved it for the test build:
//! the two further ranges are now guarded by default, and `LARP_GI_ULTRA_FIX_WIDE=0`/`off`
//! leaves them as shipped. A faint 1 px residue the guard does not touch is still open (H1).
//!
//! FAVELA (2026-12-20, s19-gi-ultra-parte2): what the two further ranges are, read from the
//! title's code. `sr_init_reset` copies +0x60 into the opaque and alpha reflections' range and
//! +0x70 into the one of the third material class, and the code that makes the constants knows
//! [1, 1]: it takes [1, 2] for it, so there never was a division by zero there. The material mask
//! pass adds N.V to the roughness, runs the sum through the range and, where a dither falls under
//! the result, marks the pixel "no ray" (the alpha pre-pass does the same for itself). [1, 2], as
//! high and the shipped ultra have it, gives rays to smooth paint seen from the front; medium's
//! [0.5, 1] and [0.25, 0.75] take them away: the probable cause of the matte paint of the guarded
//! ultra row, and perhaps part of why the speckle fell. Two limits, read in the same code: the
//! result is first multiplied by a ramp of the roughness (from 0.01 to 0.015 as the image has it,
//! from 0.2 to 0.25 for material kind 2), so a mirror-like surface (still water) keeps its rays with any of
//! these ranges; and the constants take the lower of the row's range and one the title sets while
//! it runs, not read here. Three switches tell the causes apart, each off unless set:
//! `LARP_GI_ULTRA_FIX_WIDE=high` gives the two ranges high's values;
//! `LARP_GI_ULTRA_REFLECT=half` gives the ultra row the other rows' shift of the reflections'
//! size (+0x20, +0x24, +0x28: opaque, alpha, water; 1 for 0), half the screen's as the console
//! runs them; `LARP_GI_ULTRA_TAPS=high` gives it high's counts of the reflection filters' taps
//! (+0x2c, +0x30: 2 for 16, which the constants make 8 for 64 in the spatial filters).
//!
//! FAVELA (2026-12-22, from larp-more-better v0.8.1 82a3657a's `rtultra.rs`, GPL-3.0-or-later):
//! two more switches to tell the blue of the motel's ceiling apart, each off unless set. Where that
//! fork is asked for ultra it gives the row high's atlas of light probes (+0xF0: 16 for 32), for 32
//! overflowed in pink and blue in mirrors indoors there, and high's spacing of them (+0x00, +0x04,
//! +0x0C). `LARP_GI_ULTRA_ATLAS=high` is the first alone, `LARP_GI_ULTRA_PROBES=high` the second
//! alone. That the blue here is that one is not known; high's spacing has fewer probes than
//! ultra's: it is for finding the cause, not for playing.
//!
//! FAVELA (2026-12-23, s28-gicausa): the two further ranges are left as shipped again, so ultra
//! keeps all its rays. The speckle the guard hid came from the reflections' temporal resolves,
//! whose group memory is too small for a trace as wide as the screen: columns of colour every eight
//! pixels, repaired since 20/12 (`LARP_GI_ULTRA_CACHE`). The same walk through the motel without the
//! guard: 9 frames of 221 with strong points and 11 with weak ones on 18/12, none of 265 now.
//! `LARP_GI_ULTRA_FIX_WIDE=1` puts the guard back.
//!
//! Every byte of the four rows' ranges is compared first; on any difference (another build)
//! nothing is written. `LARP_GI_ULTRA_FIX=0` writes nothing.
//!
//! From skuza-oss/vodka PR #533 (aqu1nex), port of Nerr/larp-nerr f73e22b (GPL-3.0-or-later).

/// The table, by offset in the image.
const TABLE: usize = 0x6B4_D760;
/// A row's size, and the ultra row's number.
const ROW: usize = 0x100;
const ULTRA: usize = 3;
/// The three ranges in a row.
const RANGES: [usize; 3] = [0x80, 0x90, 0xA0];

/// Each row's range as this build ships it (all three of a row alike).
const SHIPPED: [[f32; 4]; 4] = [
    [0.5, 1.0, 0.5, 0.5],
    [0.75, 1.0, 0.75, 0.75],
    [0.0, 0.25, 0.0, 0.0],
    [1.0, 1.0, 1.0, 1.0],
];

/// What the ultra row gets: medium's ranges (larp-rt-ultra's `SAFE_RANGE`).
const GUARDED: [f32; 4] = [0.75, 1.0, 0.75, 0.75];

/// The two further range-shaped fields of a row (see the header): their offsets, each row's
/// shipped value there (low to ultra, from the shipped image's bytes), and what the ultra row
/// gets where the guard is asked for (medium's value at the same offset).
const RANGES_WIDE: [usize; 2] = [0x60, 0x70];
const SHIPPED_WIDE: [[[f32; 4]; 2]; 4] = [
    [[0.5, 1.0, 0.5, 0.5], [0.25, 0.75, 0.25, 0.25]],
    [[0.5, 1.0, 0.5, 0.5], [0.25, 0.75, 0.25, 0.25]],
    [[1.0, 2.0, 1.0, 1.0], [0.5, 0.75, 0.5, 0.5]],
    [[1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0]],
];
const GUARDED_WIDE: [[f32; 4]; 2] = [[0.5, 1.0, 0.5, 0.5], [0.25, 0.75, 0.25, 0.25]];

/// The row the two further ranges take this run: none, as shipped, unless asked (since 23/12, see
/// the header); medium's with `LARP_GI_ULTRA_FIX_WIDE=1` (`on`, `medium`: the default from the test
/// build 0.6.22 until then), high's with `=high`.
fn wide_asked() -> Option<(&'static str, [[f32; 4]; 2])> {
    match std::env::var("LARP_GI_ULTRA_FIX_WIDE").as_deref().map(str::trim) {
        Ok("1" | "on" | "medium") => Some(("medium", GUARDED_WIDE)),
        Ok("high") => Some(("high", SHIPPED_WIDE[HIGH])),
        _ => None,
    }
}

/// The high row's number.
const HIGH: usize = 2;

/// Whole-number fields of a row that a switch gives the ultra row from the high row.
struct Counts {
    switch: &'static str,
    value: &'static str,
    /// What the fields are, for the log.
    what: &'static str,
    fields: &'static [usize],
    /// The shipped value of every field, low to ultra.
    shipped: [u32; 4],
}

const COUNTS: [Counts; 6] = [
    Counts {
        switch: "LARP_GI_ULTRA_REFLECT",
        value: "half",
        what: "the reflections' size (opaque, alpha, water) as a shift of the screen's",
        fields: &[0x20, 0x24, 0x28],
        shipped: [1, 1, 1, 0],
    },
    Counts {
        switch: "LARP_GI_ULTRA_TAPS",
        value: "high",
        what: "the reflection filters' counts of taps",
        fields: &[0x2C, 0x30],
        shipped: [2, 2, 2, 16],
    },
    Counts {
        switch: "LARP_GI_ULTRA_ATLAS",
        value: "high",
        what: "the probes' atlas",
        fields: &[0xF0],
        shipped: [16, 16, 16, 32],
    },
    Counts {
        switch: "LARP_GI_ULTRA_PROBES",
        value: "high",
        what: "the probes' spacing",
        fields: &[0x00],
        shipped: [32, 32, 32, 8],
    },
    Counts {
        switch: "LARP_GI_ULTRA_PROBES",
        value: "high",
        what: "the probes' multiple",
        fields: &[0x04],
        shipped: [2, 4, 4, 1],
    },
    Counts {
        switch: "LARP_GI_ULTRA_PROBES",
        value: "high",
        what: "the probes' scale (bits of a float: 2.0 for 4.0)",
        fields: &[0x0C],
        shipped: [0x4000_0000, 0x4000_0000, 0x4000_0000, 0x4080_0000],
    },
];

/// Gives the ultra row of the table at `table` the high row's values of `counts`, when every row
/// holds this build's; whether it did.
///
/// # Safety
/// The table's four rows are mapped and writable at `table`, and no title thread runs.
unsafe fn take_counts(table: usize, counts: &Counts) -> bool {
    for (row, shipped) in counts.shipped.iter().enumerate() {
        for field in counts.fields {
            // SAFETY: inside the table, mapped by the caller.
            let found = unsafe { ((table + row * ROW + field) as *const u32).read_unaligned() };
            if found != *shipped {
                tracing::warn!(
                    target: "larp_gpu::host",
                    "gi ultra: row {row} +{field:#x} is {found}, not this build's {shipped}; {} is left out",
                    counts.switch
                );
                return false;
            }
        }
    }
    for field in counts.fields {
        // SAFETY: the ultra row's field, as above.
        unsafe { ((table + ULTRA * ROW + field) as *mut u32).write_unaligned(counts.shipped[HIGH]) };
    }
    tracing::info!(
        target: "larp_gpu::host",
        "gi ultra: {}={}: {} is now high's {} in the ultra row (was {})",
        counts.switch, counts.value, counts.what, counts.shipped[HIGH], counts.shipped[ULTRA]
    );
    true
}

/// The three kinds of surface's shift of the reflections' size (opaque, alpha, water).
const REFLECT: &[usize] = COUNTS[0].fields;

/// `LARP_FULL_REFLECTIONS` (off by default): gives the rows below ultra the ultra row's shift of
/// the reflections' size (0: traced at the screen's own size), when all four rows of `table` hold
/// this build's; whether it did. From skuza-oss/vodka v0.9.0 `full_reflections` (GPL-3.0; Beer,
/// larp-more-better, freyandere #5090).
fn full_size(table: &mut [u8]) -> bool {
    let at = |row: usize, field: usize| row * ROW + field..row * ROW + field + 4;
    let as_shipped = COUNTS[0].shipped.iter().enumerate().all(|(row, shipped)| {
        REFLECT.iter().all(|&field| table.get(at(row, field)) == Some(&shipped.to_le_bytes()[..]))
    });
    if as_shipped {
        for row in 0..ULTRA {
            for &field in REFLECT {
                table[at(row, field)].copy_from_slice(&COUNTS[0].shipped[ULTRA].to_le_bytes());
            }
        }
    }
    as_shipped
}

/// [`full_size`] on the image mapped at `base` (`size` bytes), with the switch.
///
/// # Safety
/// As [`install`]'s. Before it: `LARP_GI_ULTRA_REFLECT` changes the row this compares.
pub unsafe fn full_reflections(base: usize, size: usize) {
    if !larp_core::switch::on("LARP_FULL_REFLECTIONS") {
        return;
    }
    if TABLE + 4 * ROW > size {
        tracing::info!(target: "larp_gpu::host", "full reflections: the image is too small for this build's table; nothing written");
        return;
    }
    // SAFETY: the table is inside the mapped image (checked above), writable, and nothing else
    // reads or writes it before the title runs (by the caller).
    let table = unsafe { std::slice::from_raw_parts_mut((base + TABLE) as *mut u8, 4 * ROW) };
    if full_size(table) {
        tracing::info!(
            target: "larp_gpu::host",
            "full reflections: LARP_FULL_REFLECTIONS: the ray-traced reflections are traced at the screen's own size at every global illumination level"
        );
    } else {
        tracing::warn!(target: "larp_gpu::host", "full reflections: the quality table is not this build's; nothing written");
    }
}

/// Guards the ultra row of the image mapped at `base` (`size` bytes).
///
/// # Safety
/// The image is mapped at `base` for `size` bytes, its `.data` writable, and no title thread runs.
pub unsafe fn install(base: usize, size: usize) {
    if std::env::var("LARP_GI_ULTRA_FIX").is_ok_and(|v| matches!(v.trim(), "0" | "off")) {
        tracing::info!(target: "larp_gpu::host", "gi ultra: LARP_GI_ULTRA_FIX=0, the ultra row is left as shipped");
        return;
    }
    if TABLE + 4 * ROW > size {
        tracing::info!(target: "larp_gpu::host", "gi ultra: the image is too small for this build's table; nothing written");
        return;
    }
    let at = |row: usize, range: usize| base + TABLE + row * ROW + range;
    // SAFETY (all reads below): inside the mapped image, checked above.
    let read = |addr: usize| -> [f32; 4] { unsafe { (addr as *const [f32; 4]).read_unaligned() } };
    for (row, shipped) in SHIPPED.iter().enumerate() {
        for range in RANGES {
            let found = read(at(row, range));
            if found.map(f32::to_bits) != shipped.map(f32::to_bits) {
                tracing::warn!(
                    target: "larp_gpu::host",
                    "gi ultra: row {row} +{range:#x} is {found:?}, not this build's {shipped:?}; the ultra row is left as it is"
                );
                return;
            }
        }
    }
    for range in RANGES {
        // SAFETY: the ultra row's range, inside the image's `.data` (checked above), writable before
        // the title runs (by the caller).
        unsafe { (at(ULTRA, range) as *mut [f32; 4]).write_unaligned(GUARDED) };
    }
    tracing::info!(target: "larp_gpu::host", "gi ultra: the ultra row's three reflection ranges were [1, 1, 1, 1] (a division by zero); now medium's {GUARDED:?}");
    for counts in COUNTS.iter().filter(|c| std::env::var(c.switch).is_ok_and(|v| v.trim() == c.value)) {
        // SAFETY: the table is inside the image (checked above), writable before the title runs.
        unsafe { take_counts(base + TABLE, counts) };
    }
    if let Some((from, values)) = wide_asked() {
        for (i, range) in RANGES_WIDE.iter().enumerate() {
            for (row, shipped) in SHIPPED_WIDE.iter().enumerate() {
                let found = read(at(row, *range));
                if found.map(f32::to_bits) != shipped[i].map(f32::to_bits) {
                    tracing::warn!(
                        target: "larp_gpu::host",
                        "gi ultra wide: row {row} +{range:#x} is {found:?}, not this build's {:?}; the two further ranges are left as they are",
                        shipped[i]
                    );
                    return;
                }
            }
        }
        for (i, range) in RANGES_WIDE.iter().enumerate() {
            // SAFETY: as the three ranges above.
            unsafe { (at(ULTRA, *range) as *mut [f32; 4]).write_unaligned(values[i]) };
        }
        tracing::info!(target: "larp_gpu::host", "gi ultra wide: the ultra row's two further ranges at +0x60/+0x70 were [1, 1, 1, 1]; now {from}'s {values:?} (LARP_GI_ULTRA_FIX_WIDE)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake image: zeroed but for the four rows' ranges, as shipped.
    fn fake_image() -> Vec<u8> {
        let mut img = vec![0u8; TABLE + 4 * ROW];
        let put = |img: &mut Vec<u8>, row: usize, range: usize, v: [f32; 4]| {
            let at = TABLE + row * ROW + range;
            for (i, f) in v.iter().enumerate() {
                img[at + i * 4..at + i * 4 + 4].copy_from_slice(&f.to_le_bytes());
            }
        };
        for (row, shipped) in SHIPPED.iter().enumerate() {
            for range in RANGES {
                put(&mut img, row, range, *shipped);
            }
        }
        for (row, shipped) in SHIPPED_WIDE.iter().enumerate() {
            for (i, range) in RANGES_WIDE.iter().enumerate() {
                put(&mut img, row, *range, shipped[i]);
            }
        }
        img
    }

    fn get(img: &[u8], row: usize, range: usize) -> [f32; 4] {
        let at = TABLE + row * ROW + range;
        std::array::from_fn(|i| f32::from_le_bytes(img[at + i * 4..at + i * 4 + 4].try_into().unwrap()))
    }

    #[test]
    fn the_three_ranges_are_guarded_and_the_wide_ones_only_when_asked() {
        // SAFETY: these tests are the only callers of `install` in this binary's test run.
        unsafe { std::env::remove_var("LARP_GI_ULTRA_FIX") };
        unsafe { std::env::remove_var("LARP_GI_ULTRA_FIX_WIDE") };
        let mut img = fake_image();
        // SAFETY: `img` outlives the call and is larger than TABLE + 4 * ROW.
        unsafe { install(img.as_mut_ptr() as usize, img.len()) };
        for range in RANGES {
            assert_eq!(get(&img, ULTRA, range), GUARDED, "+{range:#x}");
        }
        // By default the two further ranges stay as shipped (since 23/12: every ray ultra asks for).
        for range in RANGES_WIDE {
            assert_eq!(get(&img, ULTRA, range), [1.0, 1.0, 1.0, 1.0], "+{range:#x}");
        }
        // Other rows untouched.
        assert_eq!(get(&img, 2, 0x80), SHIPPED[2]);

        // The guard of the test build 0.6.22, where it is asked for; `0` is the default said aloud.
        for (said, wide) in [("0", SHIPPED_WIDE[ULTRA]), ("off", SHIPPED_WIDE[ULTRA]), ("1", GUARDED_WIDE), (" medium ", GUARDED_WIDE)] {
            unsafe { std::env::set_var("LARP_GI_ULTRA_FIX_WIDE", said) };
            let mut img = fake_image();
            // SAFETY: as above.
            unsafe { install(img.as_mut_ptr() as usize, img.len()) };
            unsafe { std::env::remove_var("LARP_GI_ULTRA_FIX_WIDE") };
            for (i, range) in RANGES_WIDE.iter().enumerate() {
                assert_eq!(get(&img, ULTRA, *range), wide[i], "{said:?}: +{range:#x}");
            }
            for range in RANGES {
                assert_eq!(get(&img, ULTRA, range), GUARDED, "{said:?}: +{range:#x}");
            }
        }

        unsafe { std::env::set_var("LARP_GI_ULTRA_FIX_WIDE", "high") };
        let mut img = fake_image();
        // SAFETY: as above.
        unsafe { install(img.as_mut_ptr() as usize, img.len()) };
        unsafe { std::env::remove_var("LARP_GI_ULTRA_FIX_WIDE") };
        // High's own values, and no other row or byte changed.
        let mut want = fake_image();
        for (at, v) in RANGES.map(|r| (r, GUARDED)).into_iter().chain([(0x60, [1.0, 2.0, 1.0, 1.0]), (0x70, [0.5, 0.75, 0.5, 0.5])]) {
            for (i, f) in v.iter().enumerate() {
                let at = TABLE + ULTRA * ROW + at + i * 4;
                want[at..at + 4].copy_from_slice(&f32::to_le_bytes(*f));
            }
        }
        assert!(img == want);
    }

    /// What the title's constants make of a range: the share of a pixel's rays it takes away at
    /// `x` = N.V + roughness ([1, 1] is the title's own spelling of [1, 2]), where the ramp of the
    /// roughness is 1 and the title's own range is not the lower one (see the header).
    fn taken(range: [f32; 4], x: f32) -> f32 {
        let (start, end) = if range[0] == 1.0 && range[1] == 1.0 { (1.0, 2.0) } else { (range[0], range[1]) };
        ((x - start) / (end - start)).clamp(0.0, 1.0)
    }

    #[test]
    fn the_guarded_ranges_take_the_rays_of_smooth_paint_and_high_s_do_not() {
        // smooth paint seen from the front
        let x = 0.9 + 0.05;
        assert!(taken(GUARDED_WIDE[0], x) > 0.85);
        assert_eq!(taken(SHIPPED_WIDE[HIGH][0], x), 0.0);
        assert_eq!(taken(SHIPPED_WIDE[ULTRA][0], x), 0.0);
        // the shipped ultra row's first range is high's in all but spelling
        for x in [0.0, 0.5, 1.0, 1.25, 2.0] {
            assert_eq!(taken(SHIPPED_WIDE[ULTRA][0], x), taken(SHIPPED_WIDE[HIGH][0], x));
        }
    }

    /// The title's own table, from the prepared image (not in the repository: the file named by
    /// `LARP_TITLE_IMAGE`, passed without it): what is compared before a write is what it holds.
    #[test]
    fn the_shipped_values_are_the_title_s() {
        let Some(path) = std::env::var_os("LARP_TITLE_IMAGE") else { return };
        let file = std::fs::read(path).unwrap();
        let u32_at = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let pe = u32_at(0x3C);
        let sections = pe + 24 + (u32_at(pe + 20) & 0xFFFF);
        // (virtual address, size in the file, place in the file) of the section with the table
        let (va, _, raw) = (0..u32_at(pe + 4) >> 16)
            .map(|i| sections + 40 * i)
            .map(|s| (u32_at(s + 12), u32_at(s + 16), u32_at(s + 20)))
            .find(|(va, size, _)| (*va..va + size).contains(&TABLE))
            .unwrap();
        let mut table = file[TABLE - va + raw..][..4 * ROW].to_vec();
        for row in 0..4 {
            let range = |at| std::array::from_fn(|i| f32::from_bits(u32_at(TABLE - va + raw + row * ROW + at + 4 * i) as u32));
            assert!(RANGES.iter().all(|r| range(*r) == SHIPPED[row]), "row {row}");
            assert!((0..2).all(|i| range(RANGES_WIDE[i]) == SHIPPED_WIDE[row][i]), "row {row}");
        }
        for counts in &COUNTS {
            // SAFETY: `table` holds the four rows and outlives the call.
            assert!(unsafe { take_counts(table.as_mut_ptr() as usize, counts) }, "{}", counts.switch);
        }
    }

    #[test]
    fn the_counts_of_the_high_row_go_to_the_ultra_row_only_in_this_build() {
        let mut table = vec![0u8; 4 * ROW];
        for counts in &COUNTS {
            for (row, v) in counts.shipped.iter().enumerate() {
                for field in counts.fields {
                    table[row * ROW + field..row * ROW + field + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        for counts in &COUNTS {
            let before = table.clone();
            // SAFETY: `table` holds the four rows and outlives the call.
            assert!(unsafe { take_counts(table.as_mut_ptr() as usize, counts) });
            // (By the word: a float's change is not in its first byte.)
            for (n, (old, new)) in before.chunks_exact(4).zip(table.chunks_exact(4)).enumerate() {
                assert_eq!(old != new, counts.fields.iter().any(|f| ULTRA * ROW + f == 4 * n), "+{:#x}", 4 * n);
            }
            // made once already: the row is no longer this build's, nothing is written
            let made = table.clone();
            // SAFETY: as above.
            assert!(!unsafe { take_counts(table.as_mut_ptr() as usize, counts) });
            assert_eq!(made, table);
        }
    }

    #[test]
    fn the_levels_below_ultra_take_its_reflections_size_only_in_this_build() {
        let shipped = || {
            let mut table = vec![7u8; 4 * ROW];
            for (row, v) in COUNTS[0].shipped.iter().enumerate() {
                for field in REFLECT {
                    table[row * ROW + field..row * ROW + field + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            table
        };
        let mut table = shipped();
        assert!(full_size(&mut table));
        for (at, (old, new)) in shipped().iter().zip(&table).enumerate() {
            let field = at / ROW < ULTRA && REFLECT.contains(&(at % ROW));
            assert_eq!((*old, *new), if field { (1, 0) } else { (*old, *old) }, "+{at:#x}");
        }
        // made once already, another build's, or cut short: nothing is written
        let made = table.clone();
        assert!(!full_size(&mut table));
        assert_eq!(table, made);
        let mut other = shipped();
        other[2 * ROW + 0x24] = 2;
        let before = other.clone();
        assert!(!full_size(&mut other));
        assert_eq!(other, before);
        assert!(!full_size(&mut shipped()[..3 * ROW]));
    }

    #[test]
    fn a_row_that_differs_is_left_alone() {
        // SAFETY: these tests are the only callers of `install` in this binary's test run.
        unsafe { std::env::remove_var("LARP_GI_ULTRA_FIX") };
        let mut img = fake_image();
        let at = TABLE + 1 * ROW + 0x80;
        img[at..at + 4].copy_from_slice(&9.0f32.to_le_bytes());
        // SAFETY: as above.
        unsafe { install(img.as_mut_ptr() as usize, img.len()) };
        for range in RANGES {
            assert_eq!(get(&img, ULTRA, range), [1.0, 1.0, 1.0, 1.0], "+{range:#x}");
        }
    }
}
