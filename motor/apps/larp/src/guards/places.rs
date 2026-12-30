//! Every place of the title's code the guards write to, so that no two of them, and nothing else of
//! the layer, write to the same bytes. (A test's table: each guard has its place where it stands.)
//!
//! What the table says is held to what the guards do by `every_place_is_in_the_titles_image`, which
//! installs them all over a copy of the title's image and looks which bytes changed.

/// `(guard, rva, bytes)`.
pub const PLACES: &[(&str, usize, usize)] = &[
    ("entity_lookup", 0x50E_B805, 10),
    ("entity_lookup", 0x50E_B9D1, 7),
    ("event_slots", 0x55D_43A0, 7),
    ("event_slots", 0xAD_5DB0, 7),
    ("async_jobs", 0x5B7_B100, 5),
    ("async_jobs", 0x5_4982, 10),
    ("async_jobs", 0x256_FD63, 10),
    ("draw_records", 0xCB_A720, 5),
    ("draw_records", 0x4F3_FC06, 5),
    ("draw_records", 0x8_FC48, 5),
    ("title_stops", 0x227_9DAA, 1),
    ("title_stops", 0x2B2_2571, 30),
    ("map_types", 0x96_2D70, 15),
    ("map_types", 0x5AB_BA40, 5),
    ("map_types", 0x5CA_7F08, 5),
    ("audio_effects", 0x4E5_9848, 7),
    ("audio_effects", 0x4E5_9AB6, 10),
    ("spins", 0x4B8A, 33),
    ("spins", 0x4D9_DA60, 80),
    ("spins", 0x3_1E30, 16),
    ("named_room", super::named_room::NAMED_ASKS.0, 5),
    ("named_room", super::named_room::OBJECTS_ASKS.0, 5),
    ("ray_room", super::ray_room::CALL.0, 5),
    ("return_lists", super::return_lists::NAMED[0].0, 7),
    ("return_lists", super::return_lists::NAMED[1].0, 7),
    ("return_lists", super::return_lists::NAMED[2].0, 7),
    ("return_lists", super::return_lists::NAMED[3].0, 7),
    ("return_lists", super::return_lists::HALVES[0].0, 7),
    ("return_lists", super::return_lists::HALVES[1].0, 7),
    ("return_lists", super::return_lists::HALVES[2].0, 7),
    ("return_lists", super::return_lists::HALVES[3].0, 7),
    ("many_doors", super::many_doors::READS.0, super::many_doors::READS.1.len()),
    ("many_doors", super::many_doors::ADDS.0, super::many_doors::ADDS.1.len()),
    ("short_stops", super::short_stops::UPLOADS.0, super::short_stops::UPLOADS.1.len()),
    ("short_stops", super::short_stops::REQUEST.0, super::short_stops::REQUEST.1.len()),
    ("short_stops", super::short_stops::ELEMENTS.0, super::short_stops::ELEMENTS.1.len()),
    ("shared_pages", super::shared_pages::PLACE.0, super::shared_pages::PLACE.1),
    ("stale_job", super::stale_job::CALL.0, 5),
    ("job_wake", super::job_wake::LOOKS.0, super::job_wake::LOOKS.1.len()),
    ("light_cache", super::light_cache::ASKED.0, super::light_cache::ASKED.1.len()),
    ("script_end", super::script_end::CALL.0, 5),
    ("visible_list", super::visible_list::ONE.0, super::visible_list::ONE.1.len()),
    ("visible_list", super::visible_list::MANY.0, super::visible_list::MANY.1.len()),
];

/// Whether `rva` is in a place of the table.
pub fn has(rva: usize) -> bool {
    PLACES.iter().any(|&(_, at, len)| (at..at + len).contains(&rva))
}

#[test]
fn no_two_guards_write_to_the_same_bytes() {
    for (i, &(what, at, len)) in PLACES.iter().enumerate() {
        for &(other, there, much) in &PLACES[i + 1..] {
            assert!(at + len <= there || there + much <= at, "{what} +{at:#x} and {other} +{there:#x}");
        }
    }
}

/// The addresses in the code (not the comments) of `text`: each number of five to nine hexadecimal
/// digits, the image's own base taken off.
fn addresses(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    for line in text.lines() {
        let code = line.split("//").next().unwrap_or_default();
        for part in code.split("0x").skip(1) {
            let digits: String = part.chars().take_while(|c| c.is_ascii_hexdigit() || *c == '_').filter(|c| *c != '_').collect();
            if (5..=9).contains(&digits.len()) && let Ok(n) = usize::from_str_radix(&digits, 16) {
                found.push(n.checked_sub(0x1_4000_0000).unwrap_or(n));
            }
        }
    }
    found
}

/// Every other file of the layer that writes to the title's code names its places by address: none is
/// in a guard's, nor so close before one that what it writes could reach into it.
#[test]
fn nothing_else_of_the_layer_names_a_place_of_a_guards() {
    // The longest run of bytes another file writes at one address.
    const LONGEST: usize = 32;
    let own = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let (mut files, mut seen) = (vec![own.join("src"), own.join("../../crates/larp-game/src"), own.join("../../crates/larp-hle/src")], 0);
    while let Some(path) = files.pop() {
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "guards") {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            }
            continue;
        }
        if path.extension().is_none_or(|e| e != "rs") || path.ends_with("guards.rs") {
            continue;
        }
        let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        for n in addresses(&text) {
            seen += 1;
            for &(what, at, len) in PLACES {
                assert!(!(at.saturating_sub(LONGEST) + 1..at + len).contains(&n), "{}: {n:#x} is by {what}'s +{at:#x}", path.display());
            }
        }
    }
    assert!(seen > 1000, "{seen} addresses read");
}

#[test]
fn an_address_is_read_as_the_code_writes_it() {
    assert_eq!(addresses("f(0x25E_6310, &[0xF0, 0x48]); // 0x4F2_AAD0\nlet a = 0x1_4000_4B40 + 0x4B40;"), [0x25E_6310, 0x4B40]);
}
