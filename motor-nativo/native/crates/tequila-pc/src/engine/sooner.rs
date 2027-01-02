//! Functions of the engine's own that ours are in the place of, for they come to the same outcome sooner (`crates/favela-sooner`; from Mandy, OreoFR,
//! `engine/sooner.rs`, GPL-3.0-or-later).
//!
//! Each group has a switch, `LARP_PC_SOONER_CURVES`, `_HIDDEN`, `_WAITS`, `_BALLS`, `_KEYS`, `_STAGES`, `_MARKS`, `_LINES` and `_GRIDS`: with `0` the
//! engine's own run, as they did. `LARP_PC_SOONER=0`: all of them do. So they do on a processor without AVX2, and where the code is another than the
//! one ours were compared with (a mod's among them).

/// Says the switches of the groups that are in now.
///
/// # Safety
/// The program is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Vec<&'static str> {
    if !super::enabled("LARP_PC_SOONER") {
        tracing::info!("the engine: all of its own functions run (LARP_PC_SOONER=0)");
        return Vec::new();
    }
    if !favela_sooner::usable() {
        tracing::info!("the engine: this processor has no AVX2: all of its own functions run");
        return Vec::new();
    }
    let wanted = |group: &favela_sooner::Group| super::enabled(&format!("LARP_PC_{}", group.switch));
    // SAFETY: by contract; the bytes are compared.
    let replace = |put, at, begins: &[u8; 5], ours| unsafe {
        match put {
            favela_sooner::Put::Jump => larp_loader::replace(at, begins, ours),
            favela_sooner::Put::Call => larp_loader::call_site(at, begins, ours),
        }
        .map_err(|e| e.to_string())
    };
    // SAFETY: by contract.
    let said = unsafe { favela_sooner::place(base, wanted, replace) };
    let ours: Vec<_> = said.iter().filter(|(_, done)| done.is_ok()).map(|(group, _)| group.name).collect();
    tracing::info!("the engine: {} of {} groups of its functions are ours, with the same outcome sooner (LARP_PC_SOONER): {}", ours.len(), favela_sooner::GROUPS.len(), ours.join(", "));
    for (group, done) in &said {
        if let Err(why) = done {
            tracing::warn!("the engine: {} by its own: {why}", group.name);
        }
    }
    said.iter().filter(|(_, done)| done.is_ok()).map(|(group, _)| group.switch).collect()
}
