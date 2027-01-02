//! From Windows' first call into our library to the engine's own entry point (`docs/PC_SYSTEM.md`, "The start").
//!
//! The game's program starts like any other: Windows maps it and calls its entry point. In the PC version of the file that one is ours
//! ([`crate::system::program`]). The first thread joins the recording setup worker before installing the remaining hooks and entering the engine.
//!
//! The order counts. What aims the engine's instructions elsewhere comes before what copies some of them; the settings before whom they concern;
//! the card before the renderer; and last the system, which fills in what the program asks others for.
use std::path::PathBuf;
use std::time::Instant;

use larp_core::Config;
use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

use crate::system::{self, Game};
use crate::{achievements, advice, engine, impulse, journal, mods, panels, player, render, rows, scale, scene, scripthook, session, settings, title, trainer, voz};

/// Everything of ours is in place when this comes back: with where the thread goes on, at the engine's own entry point. If the game cannot start, the
/// process ends here and says why.
/// `large`: the bytes in large pages that our allocator has.
pub fn begin(large: Option<usize>) -> usize {
    larp_core::logging::init();
    tracing::info!("the game's PC version, build {}", option_env!("TEQUILA_BUILD_ID").unwrap_or("dev"));
    if let Some(bytes) = large {
        tracing::info!("our own allocator has {} MiB in large pages ({})", bytes >> 20, larp_core::large_pages::ENV);
    }
    report_start();
    log_fps_switches();
    let why = match std::panic::catch_unwind(set_up) {
        Ok(Ok(Some(entry))) => return entry,
        // (It was started to do something for the game, and that is done.)
        Ok(Ok(None)) => system::gone(0),
        Ok(Err(why)) => why,
        // (What it was stands in the panic's own message.)
        Err(_) => "something of ours failed while starting".into(),
    };
    let why = mods::blamed(why);
    tracing::error!("the game cannot start: {why}");
    // (Without what was to be compiled before play it starts all the same, and is waiting.)
    if render::only_compiles().is_none() {
        tell(&why);
    }
    system::gone(1)
}

/// Include the time Windows spent loading the program before the first log line.
fn report_start() {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, GetProcessTimes};

    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    let [mut start, mut end, mut kernel, mut user, mut now] = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 5];
    // SAFETY: questions about this process, with room for every answer.
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut start, &mut end, &mut kernel, &mut user) != 0 {
            GetSystemTimePreciseAsFileTime(&mut now);
            tracing::info!(thread = GetCurrentThreadId(), process_ms = ticks(now).saturating_sub(ticks(start)) / 10_000, "loading: startup thread");
        }
    }
}

/// Emit one concise startup summary of the Tequila-FPS master bisect switches and all active toggle states.
fn log_fps_switches() {
    use larp_core::fps::{self, Tier};
    let fmt_opt = |opt: Option<bool>| match opt {
        Some(true) => "1",
        Some(false) => "0",
        None => "unset",
    };
    let all = fmt_opt(fps::all_env());
    let tier2 = fmt_opt(fps::tier2_env());
    // Evaluate all toggle states up front so no helper executes inside `tracing::info!`.
    let read_no_zero = fps::enabled("TEQUILA_READ_NO_ZERO", Tier::Tier0, true);
    let store_direct_read = fps::enabled("TEQUILA_STORE_DIRECT_READ", Tier::Tier0, true);
    let streamed_fast_map = fps::enabled("TEQUILA_STREAMED_FAST_MAP", Tier::Tier0, true);
    let compiled_zero_copy = fps::enabled("TEQUILA_COMPILED_ZERO_COPY", Tier::Tier0, true);
    let fast_target_bind = fps::enabled("TEQUILA_FAST_TARGET_BIND", Tier::Tier0, true);
    let barrier_tex_cache = fps::enabled("TEQUILA_BARRIER_TEX_CACHE", Tier::Tier0, true);
    let run_cache = fps::enabled("TEQUILA_RUN_CACHE", Tier::Tier0, true);
    let views_fast_vacant = fps::enabled("TEQUILA_VIEWS_FAST_VACANT", Tier::Tier0, true);
    let views_worth_fast = fps::enabled("TEQUILA_VIEWS_WORTH_FAST", Tier::Tier0, true);
    let heap_linear_scan = fps::enabled("TEQUILA_HEAP_LINEAR_SCAN", Tier::Tier0, true);
    let sure_row = fps::enabled("TEQUILA_SURE_ROW", Tier::Tier0, true);
    let journal_wal = fps::enabled("LARP_JOURNAL_WAL", Tier::Tier0, true);
    let look_over_backoff = fps::enabled("TEQUILA_FILES_LOOK_OVER_BACKOFF", Tier::Tier1, true);
    let sync_lighting_split = fps::enabled("TEQUILA_SYNC_LIGHTING_SPLIT", Tier::Tier2, false);
    let polka_present_fix = fps::enabled("TEQUILA_POLKA_PRESENT_FIX", Tier::Tier2, false);
    let buffer_deadline_20fps = fps::enabled("TEQUILA_BUFFER_DEADLINE_20FPS", Tier::Tier0, true);
    let pressure_lockfree_stats = fps::enabled("TEQUILA_PRESSURE_LOCKFREE_STATS", Tier::Tier0, true);
    let views_worth_pages = fps::enabled("TEQUILA_VIEWS_WORTH_PAGES", Tier::Tier0, true);
    let views_coming_exact = fps::enabled("TEQUILA_VIEWS_COMING_EXACT", Tier::Tier0, true);
    let pt_slots_dirty = fps::enabled("TEQUILA_PT_SLOTS_DIRTY", Tier::Tier0, true);
    let targets_list_cache = fps::enabled("TEQUILA_TARGETS_LIST_CACHE", Tier::Tier0, true);
    let submit_wait_elide = fps::enabled("TEQUILA_SUBMIT_WAIT_ELIDE", Tier::Tier0, true);
    let sl_tag_null_cmd = fps::enabled("TEQUILA_SL_TAG_NULL_CMD", Tier::Tier0, true);
    let xma_fast_loop = fps::enabled("TEQUILA_XMA_FAST_LOOP", Tier::Tier0, true);
    let xma_pool = fps::enabled("TEQUILA_XMA_POOL", Tier::Tier0, true);
    let reverb_simd = fps::enabled("LARP_REVERB_SIMD", Tier::Tier0, true)
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma");
    let bcpack_fast_scratch = fps::enabled("TEQUILA_BCPACK_FAST_SCRATCH", Tier::Tier0, true);
    let mods_scoped_job_hooks = fps::enabled("TEQUILA_MODS_SCOPED_JOB_HOOKS", Tier::Tier1, true);
    let places_own_guard = fps::enabled("TEQUILA_PLACES_OWN_GUARD", Tier::Tier0, true);
    let recorder_fast_cell = render::recorder::recorder_fast_cell_enabled();
    let order_ready_fix = engine::order::order_ready_fix_enabled();
    let futex_fast_wake = engine::futex::futex_fast_wake_enabled();
    let streamed_adaptive_kept = system::streamed_adaptive_kept_enabled();
    let rt_shared_scratch = render::rays::rt_shared_scratch_enabled();
    let upload_chunks_scale = render::files_card::upload_chunks_scale_enabled();
    let larp_x3d_ccd = system::x3d_ccd_state();
    let larp_x3d_ccd_enabled = system::x3d_ccd_enabled();
    tracing::info!(
        all,
        tier2,
        read_no_zero,
        store_direct_read,
        streamed_fast_map,
        compiled_zero_copy,
        fast_target_bind,
        barrier_tex_cache,
        run_cache,
        views_fast_vacant,
        views_worth_fast,
        heap_linear_scan,
        sure_row,
        journal_wal,
        look_over_backoff,
        sync_lighting_split,
        polka_present_fix,
        buffer_deadline_20fps,
        pressure_lockfree_stats,
        views_worth_pages,
        views_coming_exact,
        pt_slots_dirty,
        targets_list_cache,
        submit_wait_elide,
        sl_tag_null_cmd,
        xma_fast_loop,
        xma_pool,
        reverb_simd,
        bcpack_fast_scratch,
        mods_scoped_job_hooks,
        places_own_guard,
        recorder_fast_cell,
        order_ready_fix,
        futex_fast_wake,
        streamed_adaptive_kept,
        rt_shared_scratch,
        upload_chunks_scale,
        larp_x3d_ccd,
        larp_x3d_ccd_enabled,
        "favela-fps: master TEQUILA_FPS_ALL={all} TEQUILA_FPS_TIER2={tier2}"
    );
}

/// Says it in a window if nobody can read the log.
fn tell(why: &str) {
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // (It may be before the language is chosen.)
    larp_core::i18n::initialize(None);
    let in_portuguese = larp_core::i18n::language().starts_with("pt");
    // SAFETY: plain calls, with texts that have an end.
    unsafe {
        if GetStdHandle(STD_ERROR_HANDLE).is_null() {
            let (text, name) = (wide(&format!("{}: {why}.", if in_portuguese { "O jogo n\u{e3}o p\u{f4}de abrir" } else { "The game cannot start" })), wide(larp_core::marca::MOTOR));
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), name.as_ptr(), MB_OK | MB_ICONERROR);
        }
    }
}

/// Where everything is.
struct Folders {
    /// The game's own files.
    game: PathBuf,
    /// Ours beside the program.
    program: PathBuf,
    /// What the player would miss: saves, settings, what else the game keeps.
    data: PathBuf,
    /// The one with the saves of the profile that plays.
    own: PathBuf,
    /// What can be made again.
    cache: Config,
}

impl Folders {
    fn find() -> Result<Folders, String> {
        let config = Config::load().map_err(said)?;
        let program = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned())).ok_or("the program does not know where it is")?;
        // The game's folder is the one named, else that of the program.
        let game = config.game_dir.clone().unwrap_or_else(|| program.clone());
        if !game.join(title::PROGRAM).is_file() {
            return Err(format!("the game's files are not in {} (LARP_GAME_DIR names their folder)", game.display()));
        }
        let data = config.data_subdir(&format!("{:08X}", title::ID)).map_err(said)?;
        Ok(Folders { game, program, own: data.clone(), data, cache: config })
    }

    /// A folder of the player's, which is there afterwards.
    fn kept(&self, name: &str) -> Result<PathBuf, String> {
        let folder = self.own.join(name);
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        Ok(folder)
    }

    fn made(&self, name: &str) -> Result<PathBuf, String> {
        self.cache.cache_subdir(name).map_err(said)
    }
}

fn said(why: impl Into<Box<dyn std::error::Error>>) -> String {
    let why = why.into();
    let causes = std::iter::successors(Some(&*why), |e| e.source());
    causes.map(ToString::to_string).collect::<Vec<_>>().join(": ")
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|text| !text.trim().is_empty())
}

/// The game as the system is told of it.
fn game(at: &Folders) -> Result<Game, String> {
    // The engine has its settings for two consoles, and asks which of them it is on: the larger one's are the usual, `LARP_CONSOLE=series-s` asks for
    // the smaller one's, which cost less.
    let small = variable("LARP_CONSOLE").is_some_and(|which| which.trim().eq_ignore_ascii_case("series-s"));
    // The add-ons the player has, as they name them.
    let owned = variable("LARP_OWNED").or_else(|| variable("LARP_XSTORE_LOCAL_DURABLE_IDS")).unwrap_or_default();
    // (Or all of them, or some more, by the menu's row and Darner's variable.)
    let console = variable("LARP_DLC_OWNED").unwrap_or_default();
    let console = match console.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => String::new(),
        "1" | "on" | "true" | "yes" | "all" => system::EVERY_ADD_ON.to_owned(),
        _ => console,
    };
    // Textures are kept as they are once unpacked, up to so many bytes, and never into the last of the disk.
    let gigabytes = variable("LARP_DSTORAGE_CACHE_GB").and_then(|text| text.trim().parse::<u64>().ok()).unwrap_or(256);
    Ok(Game {
        id: title::ID,
        folder: at.game.clone(),
        temporary: at.kept("temp")?,
        unpacked: if gigabytes == 0 { None } else { Some((at.made("dstorage")?, gigabytes.saturating_mul(1 << 30))) },
        saves: at.kept("saves")?,
        storage: at.kept("storage")?,
        storage_bytes: title::STORAGE_BYTES,
        model: if small { "Xbox Series S" } else { "Xbox Series X" },
        owned: format!("{owned},{console}").split(|c: char| c == ',' || c.is_whitespace()).map(|id| id.trim().to_owned()).filter(|id| !id.is_empty()).collect(),
        copies: at.made("images")?,
        answers: tequila_input::imports().into_iter().chain(tequila_sound::imports()).collect(),
        messages: |window, message, wparam, lparam| tequila_input::window_message(window as isize, message, wparam, lparam),
        stop: tequila_input::shut_down,
        says: tequila_sound::line,
        stream_budget: variable("LARP_STREAM_BUDGET_MB").and_then(|text| text.trim().parse::<u64>().ok()).map(|mb| mb << 20),
    })
}

/// `nv-profile --mb <MiB>`: the menu's row for the driver's store of programs starts the program so, as administrator.
fn asks_for_room(mut arguments: impl Iterator<Item = String>) -> Option<u32> {
    let asked = arguments.next()? == "nv-profile" && arguments.next()? == "--mb";
    arguments.next().filter(|_| asked)?.parse().ok().filter(|mib| [1024, 2048].contains(mib))
}

/// Read only the startup choices. A preparation process must never create or
/// update settings, initialize input, or run the game's crash recovery.
fn card_options(at: &Folders) -> render::cvv::Options {
    let path = at.data.join(settings::file_name());
    let text = match larp_core::patience::Patience::of(std::time::Duration::from_secs(3)).with(|| larp_core::text::read(&path)) {
        Ok(text) if !text.contains('\0') => text,
        Ok(_) => {
            tracing::warn!("settings: {} is not text", path.display());
            String::new()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            tracing::warn!("settings: {} could not be read: {e}", path.display());
            String::new()
        }
    };
    render::cvv::options(&text, variable("LARP_CVV").as_deref(), variable("LARP_ADAPTER").as_deref())
}

/// Where the game begins; nothing: this process is not for playing.
fn set_up() -> Result<Option<usize>, String> {
    if let Some(mib) = asks_for_room(std::env::args().skip(1)) {
        render::keep_room(mib)?;
        tracing::info!("the driver keeps {mib} MiB for this program's programs from the next start on");
        return Ok(None);
    }
    // (FAVELA: the player's benchmark puts its own environment right before anything reads it, and refuses what is no copy of the data.)
    if render::only_compiles().is_none() {
        crate::funcoes::bench::product::begin();
    }
    system::after_the_one_before();
    system::process();
    let own = system::program::own().ok_or("this is not the game's PC program (`pc-program` makes it)")?;
    let is = own.hash.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    if is != title::BUILD {
        return Err(format!("the program was made from another build of the game ({is})"));
    }
    if !own.name.is_empty() {
        tracing::info!("this version: {}", own.name);
    }
    let mut at = Folders::find()?;
    tracing::info!("the game's files: {}; the player's: {}; what can be made again: {}", at.game.display(), at.data.display(), at.cache.cache_dir.display());
    let places = render::Places {
        programs: variable("LARP_PC_RENDER_PACK").map_or_else(|| at.program.join("render.pack"), PathBuf::from),
        pipelines: at.made("pipelines")?,
    };
    if let Some(threads) = render::only_compiles() {
        let options = card_options(&at);
        render::cvv::ask(options.cvv);
        render::choose_card(options.adapter);
        tracing::info!("preparing pipelines: nvapi_cvv requested = {}, adapter preference = {:?}", options.cvv, options.adapter);
        render::card()?;
        return render::compile_everything(&places, threads).map(|()| None);
    }
    if !system::alone(&at.data)? {
        tracing::warn!("the game runs already, with what is in {}: it is in front now", at.data.display());
        return Ok(None);
    }
    tracing::info!("the PC: {}", panels::pc());
    // (FAVELA: antes de o jogo, ou um save trazido de fora, mexer nos saves.)
    system::pontos::ao_abrir(&at.data);
    at.own = player::begins(&at.data, &at.game);
    render::begins_again(&places);
    crate::funcoes::idioma::begins(&at.data.join("settings.ini"));
    crate::funcoes::antes_dos_mods();
    // (Mods may leave no long stretch of low addresses free.)
    render::space::reserve_low_addresses_early();
    // (Others' changes go into the program as it is, before ours.)
    let (vicehook_clients, bbc_clients) = mods::load_mods(own.info.size_of_image, own.info.entry_rva);
    mods::truekeys::begin(&at.game, own.info.size_of_image);
    let image = larp_loader::own_program(own.info, at.game.join(title::PROGRAM)).map_err(said)?;
    let base = image.base();
    settings::load(at.data.join(settings::file_name()));
    // The general ini reader treats '#' as a comment, including the menu's "#2".
    // A launcher-selected LUID still takes precedence over this preference.
    if let Some(which) = card_options(&at).adapter {
        render::choose_card(Some(which));
    }
    rows::begins(base, image.info().size_of_image as usize, &at.data.join("menu_style.ini"));
    larp_core::i18n::initialize(None);
    tequila_overlay::overlay::set_translator(larp_core::i18n::lookup);
    panels::load(at.data.join(settings::file_name()));
    panels::f1::f9();
    crate::online::comeca();
    trainer::rows::load(&at.data.join(settings::file_name()));
    crashes(&at, base);
    // (Before anybody asks for a screen in HDR; the end turns it back.)
    larp_hdr::begin(&at.data.join(settings::file_name()), render::hdr::wanted(), system::first_screens_name());
    let game = game(&at)?;
    // (Before the engine has them; those of the player's profile. FAVELA: our own restore points do the same where the launcher asks for them.)
    if !system::pontos::liga() {
        larp_backups::make(&game.saves);
    }
    session::begins(&game, &at.data);
    engine::fast_startup::before_device(&is, base, image.info());
    // (FAVELA: an online screen that types, and the benchmark, take the controls as well.)
    let host = tequila_input::Host { image: image.clone(), frame: render::frames::now, world_drawn: render::frames::world_drawn, held_out: || crate::online::tira_a_entrada_do_jogo() || scene::photo::active(), first_look: achievements::pause::first_look, ask: panels::asked, tell: panels::brief, controls_ready: trainer::controls_ready, hold: trainer::hold_controls };
    // Only the recording setup touches the title image here. All later hooks must see the moved arrays.
    let began = Instant::now();
    let recording = || {
        let start = Instant::now();
        engine::threads::recording_threads(base);
        start.elapsed()
    };
    std::thread::scope(|scope| {
        let Ok(worker) = std::thread::Builder::new().name("pc-recording".into()).spawn_scoped(scope, recording) else {
            recording();
            return render::card();
        };
        let card = Instant::now();
        let made = render::card();
        let card_ms = card.elapsed().as_millis() as u64;
        let join = Instant::now();
        let recorded = worker.join().map_err(|_| "recording thread setup panicked")?;
        tracing::info!(card_ms, recording_ms = recorded.as_millis() as u64, join_ms = join.elapsed().as_millis() as u64,
            total_ms = began.elapsed().as_millis() as u64, "loading: device and recording setup");
        made
    })?;
    journal::begins(&at.data, &own.name);
    // SAFETY: the program of this build, by the hash of the file it was made from; nothing of it has run, and this is its first thread.
    unsafe {
        let began = Instant::now();
        scale::install(base)?;
        let hooks = larp_game::hooks::hooks(title::BUILD).ok_or("the engine: there is no table for this build")?;
        render::upscaler::install(base, hooks, settings::upscaler_kept())?;
        tracing::info!(ms = began.elapsed().as_millis() as u64, "loading: scale and upscaler on startup thread");
        render::reflex::install(base, hooks);
        tequila_sound::install(base, tequila_sound::Host { begins: Some(engine::placement::sounds), ..tequila_sound::Host::from_env() })?;
        engine::install(base)?;
        render::watch_scene_bars(base);
        settings::install(base)?;
        // VISE initializes its bridge in parallel with device setup.
        // Classic clients register before profile resolution and game entry.
        vicehook_clients.finish();
        for conflict in larp_loader::hook_guard::verify_recorded("late-plugins") {
            tracing::warn!(
                site = format_args!("{:#x}", conflict.site),
                previous_owner = %conflict.prev_owner,
                mod_name = %conflict.new_owner,
                kind = ?conflict.kind,
                "mods: inline hook overwritten"
            );
        }
        render::install(base, &places)?;
        panels::install();
        advice::begins();
        achievements::install(base, &game.storage);
        crate::funcoes::conquistas::start();
        // (Only with `LARP_SCENE`: a test's.)
        scene::install(base, image.info(), &game.temporary);
        // (FAVELA: each does something only where the launcher asks for it.)
        crate::funcoes::bench::start();
        crate::funcoes::previas::start();
        // (Only with the setting `photo_mode`, and never beside a scene.)
        scene::photo::install(base, image.info());
        player::photos::install(base);
        let watch_storage = mods::title_watch::active() || mods::generic_data_rpf_watch();
        // (Before the engine opens its files.)
        mods::overlays::start(&at.game);
        system::install(title::BUILD, base, game, bbc_clients.active() || watch_storage)?;
        mods::truekeys_mod::start(&image, &at.game, &at.program);
        tequila_input::install(base, host)?;
        achievements::tell_of_steps();
        scripthook::install(title::BUILD, base);
        system::leaving::install();
        engine::fast_startup::install(&is, base, image.info())?;
        trainer::install(base);
        crate::funcoes::mods_gente::install(base);
        impulse::install();
        // Classic weather clients must have had a chance to register first.
        engine::install_weather(base)?;
        tracing::info!("the engine: every change is in place");
        engine::finish(base, image.info());
    }
    let libraries = system::libraries();
    let programs: Vec<_> = std::iter::once((title::PROGRAM, &image)).chain(libraries.iter().map(|(name, library)| (&**name, library))).collect();
    // (Only with `LARP_PC_CENSUS`.)
    system::census::install(&programs)?;
    // Native owns the title image from process start. Notify compatible mods
    // on this thread after binding imports, before handing control to the title.
    // SAFETY: the verified image and its TLS are live, and title code has not run.
    unsafe { bbc_clients.start(base, larp_loader::title_tls_index(), &at.program) };
    let watched = mods::title_watch::active();
    let watch_storage = watched || mods::generic_data_rpf_watch();
    if watch_storage {
        // SAFETY: as below. A one-shot texture provider finishes before the watcher can wrap the factory.
        unsafe { system::storage::prepare() };
    }
    // SAFETY: the import table is now final and all clients are still mapped.
    unsafe { system::storage::connect() };
    if watch_storage {
        // SAFETY: a title watcher wraps the factory only once the title runs (or early from a proxy worker).
        unsafe { system::storage::watch() };
    }
    // The title imports are complete now, including Native sound and video.
    mods::late_plugins::start(&image);
    // Load NativeQuit after every plugin so exit_game sees it only when active.
    // SAFETY: the title image is mapped and nothing of it has run yet.
    unsafe { engine::install_exit_game(base) };
    // Fast-Stream Cache opens after gdeflate_mod_guard::start() has indexed all profiles, overlays, and late plugins.
    render::start_gdeflate_cache(&at.cache.cache_dir);
    // (After every mod that starts before the game: ours go in front of theirs, and the last row is then ours.)
    if achievements::pause::asked() || achievements::pause::exit_wanted() {
        let size = image.info().size_of_image as usize;
        if watched {
            // SAFETY: nothing of the title runs yet; the image stays mapped.
            unsafe { achievements::pause::install_later(base, size) };
        } else {
            // SAFETY: nothing of the title runs yet.
            unsafe { achievements::pause::install(base, size) };
        }
    }
    // FAVELA: the subtitles read aloud. Last of all: a mod that looks for the same functions finds them as they were, and what it put there, or
    // the pads' own hook in the mixer, is gone over, not taken.
    // SAFETY: the program of this build is mapped at `base` and nothing of it runs yet; the settings are loaded.
    unsafe { voz::install(base) };
    system::ends_with_its_start();
    if watched {
        // (After every mod that starts before the title, so that the watcher finds the title's own text lookup.)
        // SAFETY: the program of this build; nothing of it has run.
        unsafe { mods::title_watch::lookup::stand_aside(base) };
    }
    // (`tequila.exe` waits for this line: apps/larp/src/native.rs.)
    tracing::info!("everything is in place; the game begins");
    larp_core::logging::write_behind();
    // SAFETY: all that the program and its libraries ask for is filled in.
    unsafe { image.enter(libraries, || {}) }.map(Some).map_err(said)
}

/// What a crash leaves behind for whoever looks for its cause.
fn crashes(at: &Folders, base: usize) {
    larp_loader::report_crashes();
    larp_loader::log_crashes_to(at.data.join("crashes.log"));
    if variable("LARP_PARACHUTE_GUARD").is_some_and(|on| on.trim() == "1") {
        // (A mission in which the engine reads past the end of what a parachute has.)
        let on = larp_loader::enable_parachute_guard(title::BUILD, base);
        tracing::info!("the parachute mission's guard is {}", if on { "on" } else { "not for this program" });
    }
    // (A mission's script that calls on something already gone.)
    let on = larp_loader::answer_gone_objects(base);
    tracing::info!("a script's call on an object that is gone is {}", if on { "answered (LARP_SCRIPT_NULL=0: not)" } else { "left to crash" });
    // An end the C library brings about (a library's own check that failed, an exception nobody took) passes every handler of crashes by.
    extern "C" fn aborted(_: i32) {
        let mut callers = [std::ptr::null_mut(); 40];
        // SAFETY: room for so many callers.
        let n = unsafe { RtlCaptureStackBackTrace(0, callers.len() as u32, callers.as_mut_ptr(), std::ptr::null_mut()) };
        let callers: Vec<_> = callers[..usize::from(n)].iter().map(|&at| larp_loader::locate(at as usize)).collect();
        larp_loader::log_crash(&format!("the process ends itself (exit code 3), called for by: {}", callers.join(" < ")));
    }
    unsafe extern "C" {
        fn signal(which: i32, handler: extern "C" fn(i32)) -> usize;
    }
    const ABORT: i32 = 22;
    // SAFETY: the C library's own function, with a handler as it wants it.
    unsafe { signal(ABORT, aborted) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_addresses_are_taken_before_mods_load() {
        let source = include_str!("start.rs");
        let at = |call: &str| source.find(call).unwrap();
        assert!(at("render::space::reserve_low_addresses_early();") < at("mods::load_mods("));
    }

    /// FAVELA: what each part needs from the ones before it.
    #[test]
    fn the_parts_begin_in_their_order() {
        let source = include_str!("start.rs");
        let order = [
            "system::pontos::ao_abrir(",
            "funcoes::idioma::begins(",
            "funcoes::antes_dos_mods(",
            "mods::load_mods(",
            "settings::load(",
            "panels::load(",
            "online::comeca(",
            "achievements::install(",
            "funcoes::conquistas::start(",
            "tequila_input::install(",
            "trainer::install(",
            "funcoes::mods_gente::install(",
            "mods::late_plugins::start(",
            "voz::install(",
            "image.enter(",
        ];
        let at: Vec<_> = order.iter().map(|call| source.find(call).unwrap()).collect();
        assert!(at.is_sorted(), "{at:?}");
    }

    #[test]
    fn an_error_is_said_with_its_causes() {
        let inner = std::io::Error::other("the disk is full");
        #[derive(Debug)]
        struct Outer(std::io::Error);
        impl std::fmt::Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("making the folder")
            }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }
        assert_eq!(said(Outer(inner)), "making the folder: the disk is full");
        assert_eq!(said("plain"), "plain");
    }

    #[test]
    fn batch_6d_toggles_are_logged_at_startup() {
        let source = include_str!("start.rs");
        for needle in [
            "streamed_adaptive_kept",
            "rt_shared_scratch",
            "upload_chunks_scale",
            "larp_x3d_ccd",
        ] {
            assert!(source.contains(needle), "missing {needle} in start.rs::log_fps_switches");
        }
    }
}
