use std::path::Path;

use anyhow::{Context, Result};

use crate::{Console, Unimplemented};

pub fn run(
    exe: &Path,
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Option<Console>,
    stream_budget: Option<u64>,
    card_budget: Option<larp_hle::cardmem::CardBudget>,
    title_args: &[String],
) -> Result<()> {
    use std::sync::Arc;
    use larp_hle::{HleResolver, HostPolicy};
    use larp_loader::{BindReport, UnimplementedPolicy, WithTitleDlls};
    use larp_loader::erro::{self, Code};

    // FAVELA: crashes are reported from the first line on (to the crash log once its place
    // is known, below), not only once the title is about to run.
    larp_loader::report_crashes();    // FAVELA (noite de 25/12, bloco 3): the crash dump's arena lines read
    // the pager's map through this pointer; only used with
    // `LARP_CRASH_ARENA_DUMP` set.
    larp_loader::describe_arena_with(larp_hle::pager::describe);

    // Before anything else lands below 4 GiB: room for the title's
    // 32-bit graphics heap (`LARP_LOW_WINDOW_MB`).
    if execute {
        larp_hle::modules::xmem::reserve_low_window();
    }
    // A title that relaunched itself: the old process must be gone first.
    larp_hle::modules::lifecycle::wait_for_previous();
    let cfg = larp_core::Config::load()?;
    let title_dir = exe.parent().unwrap_or(Path::new("."));
    // A missing manifest leaves id 0 and no storage quota.
    let manifest =
        std::fs::read_to_string(title_dir.join("MicrosoftGame.config")).unwrap_or_default();
    let title = larp_hle::runtime::Title::from_manifest(&manifest);
    let title_data = cfg.data_subdir(&format!("{:08X}", title.id))?;
    // FAVELA (30/12): um jogo por vez com os mesmos saves, a mesma trava do motor nativo
    // (`crate::playing`), antes de tocar em qualquer arquivo da pasta: o `favela-erro.txt` e o registro
    // de quedas são do jogo que já está aberto, então a recusa sai só no registro desta abertura.
    #[cfg(windows)]
    if execute && crate::playing::holds() && !crate::playing::alone(&title_data) {
        erro::stop(Code::JogoAberto, "o jogo já está aberto com estes saves; feche a outra janela para abrir de novo");
    }
    // FAVELA: the line the launcher reads when the engine stops for a reason it knows
    // (`larp_loader::erro`); an earlier run's is removed.
    erro::use_file(cfg.data_dir.join("favela-erro.txt"));
    // The crash log beside the title's data, as soon as the title's id is known.
    larp_loader::log_crashes_to(title_data.join("crashes.log"));
    let original = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let prepared = larp_loader::prepare(&original)?;
    let original_hash = prepared.original_hash.clone();
    let hash = prepared.original_hash.to_hex();
    let build = larp_game::identify(&hash);
    match build {
        Some(build) => println!("build          {} ({hash})", build.label),
        None => println!("build          unknown ({hash})"),
    }
    // FAVELA: every hook is placed by the known build's offsets; another build would run
    // without them and fail somewhere later. `FAVELA_BUILD_DESCONHECIDA=1` runs it anyway.
    if execute && build.is_none() && !larp_core::switch::on("FAVELA_BUILD_DESCONHECIDA") {
        erro::stop(Code::BuildDesconhecida, &unknown_build(exe, hash.as_str()));
    }
    let settings = cfg.data_dir.join(format!("{:08X}", title.id)).join("settings.ini");
    // FAVELA (16/12, build de teste do dono): the F10's experiments that are on, as their
    // `LARP_*` variables, before anything reads a switch (a variable already set wins).
    for (var, value) in larp_hle::settings::apply_experiments(&settings) {
        tracing::info!(target: "larp_gpu::host", "experimento do F10 ligado: {var}={value} (em medição; settings.ini [experimentos])");
        println!("experiment     {var}={value}");
    }
    // FAVELA (22/12): the card was lost in the last two runs (AMD's and Intel's cards): the ways of
    // working those drivers have had trouble with are off for this start (`LARP_SAFE_START`).
    for (var, value) in larp_hle::safestart::begin(title_data.join("favela-placa-quedas.txt")) {
        tracing::warn!(target: "larp_gpu::host", "the card was lost in the last runs: a careful start sets {var}={value} (LARP_SAFE_START=0: never)");
        println!("careful start  {var}={value}");
    }
    // FAVELA (24/12): the speed work measured as one set, where nothing above or outside set the
    // switches (`LARP_SPEED_SET`).
    let set = larp_hle::speedset::begin();
    if !set.is_empty() {
        let words: Vec<String> = set.iter().map(|(var, value)| format!("{var}={value}")).collect();
        tracing::info!(target: "larp_gpu::host", "the speed set: {} switches on (LARP_SPEED_SET=0: none): {}", set.len(), words.join(" "));
    }
    // After the three, which set switches (the F10's may turn the PC's rules off), and before any of the
    // title's code is there.
    #[cfg(windows)]
    larp_loader::configure_instructions();
    let keep = larp_hle::settings::layer_value(&settings, "keep_graphics_pipelines");
    let keep_env = std::env::var_os("LARP_KEEP_GRAPHICS_PIPELINES");
    larp_hle::modules::d3d12x::configure_graphics_pipeline_residency(keep_graphics_pipelines(
        keep_env.as_deref(),
        keep.as_deref(),
    ));
    // The driver's shader memory for this program: with `larp nv-profile`'s
    // 1 GiB or more, more of the pipelines earlier runs drew with are kept
    // (`LARP_KEEP_DRAWN_HEAP`).
    #[cfg(windows)]
    larp_hle::modules::d3d12x::configure_shader_heap(crate::nvprofile::own_heap_mb());
    let images = cfg.cache_subdir("images")?;
    larp_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?, pipelines_dir(&cfg, &settings)?);
    // Our replacement shaders, before the title starts.
    larp_hle::modules::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    // DirectStorage's decoded results, beside the translations.
    larp_hle::modules::dstorage::use_cache(cfg.cache_subdir("dstorage")?);
    // Keep an owner in this scope until the watchdog guard has joined its worker.
    let image = Arc::new(larp_loader::load(&prepared, &images)?);
    // The title's watchdog is fed while a draw or dispatch waits for its
    // pipeline (`larp_gpu::pipeline`, "wait for every pipeline").
    if let Some(heartbeat) = larp_loader::watchdog_heartbeat(image.base(), &original_hash) {
        larp_hle::modules::d3d12x::feed_watchdog_at(heartbeat);
    }
    // A frame batch take that finds the context pool empty waits for a
    // context instead of stopping at the take's own int3 (crash at
    // +0x8f67e7). On unless `LARP_BATCH_TAKE_WAIT=0`. Port of
    // skuza-oss/vodka#1428 (switchboy), GPL-3.0.
    if std::env::var_os("LARP_BATCH_TAKE_WAIT").is_none() || larp_core::switch::on("LARP_BATCH_TAKE_WAIT") {
        if larp_loader::enable_frame_batch_take(&hash, image.base()) {
            tracing::info!(target: "larp_gpu::host", "frame batch take: an empty context pool is waited out (LARP_BATCH_TAKE_WAIT)");
        } else {
            tracing::warn!(target: "larp_gpu::host", "frame batch take: recovery unavailable for this title image (LARP_BATCH_TAKE_WAIT)");
        }
    } else {
        tracing::info!(target: "larp_gpu::host", "frame batch take: recovery off (LARP_BATCH_TAKE_WAIT=0)");
    }
    // FAVELA (30/12): three more stops of the title's answered from the exception handler, each on unless
    // its switch is off, none where the title's bytes are others. Ports of Darner and vodka-continued,
    // GPL-3.0-or-later (CREDITOS.md).
    let base = image.base();
    let stops: [(&str, &str, &dyn Fn() -> bool); 3] = [
        ("a frame pool asked before it is set up", "LARP_FRAME_POOL_WAIT", &|| larp_loader::enable_frame_pool_wait(base)),
        ("a kind no table has", "LARP_KIND_LOOKUP_GUARD", &|| larp_loader::enable_kind_lookup_guard(&hash, base)),
        ("an entry of a missing script list", "LARP_SCRIPT_LIST_GUARD", &|| larp_loader::enable_script_list_guard(&hash, base)),
    ];
    for (what, switch, enable) in stops {
        if larp_core::switch::asked(switch) == Some(false) {
            tracing::info!(target: "larp_gpu::host", "title guard: {what}: off ({switch}=0)");
        } else if enable() {
            tracing::info!(target: "larp_gpu::host", "title guard: {what}: on ({switch})");
        } else {
            tracing::warn!(target: "larp_gpu::host", "title guard: {what}: not installed: other code in this title image ({switch})");
        }
    }
    // `LARP_FRAME_BATCH_POOL` (by itself on a processor of few threads): more of those contexts.
    // SAFETY: the image is mapped and none of its code has run.
    unsafe { crate::batch_contexts::install(&hash, image.base()) };

    // The program is mapped from the copy `load` wrote: the file's bytes
    // and their patched copy are not read again, and were held for the
    // whole run (two blocks of 114.7 MB each for the title, in
    // physical memory: one run's memory map).
    drop(prepared);
    drop(original);
    larp_hle::runtime::set_main_image(image.base());
    larp_hle::runtime::set_image_path(image.base(), exe);
    larp_hle::modules::kernel::set_title_args(exe, title_args);
    println!(
        "mapped at      {:#x} (preferred {:#x})",
        image.base(),
        image.info().image_base
    );
    let resolver = HleResolver::new(if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    });
    let wanted = |dll: &str| title_dll(&resolver.host, dll);
    let storage = cfg.data_subdir(&format!("{:08X}/storage", title.id))?;
    println!(
        "title          {:08X}, storage {} ({} MB)",
        title.id,
        storage.display(),
        title.storage_bytes >> 20
    );
    // The console's fixed drives: the package as `G:`, temporary files `T:`.
    larp_hle::modules::files::mount_at('G', title_dir);
    // The launcher's file mods (its Mods tab): read in place of the game's own files, never written.
    larp_hle::modules::mod_overlay::load_from_env();
    // The game's own icon on its windows, from its logo in the same folder.
    larp_hle::icon::use_folder(title_dir);
    let temp = cfg.data_subdir(&format!("{:08X}/temp", title.id))?;
    larp_hle::modules::files::mount_at('T', &temp);
    larp_hle::runtime::set_title(larp_hle::runtime::Title { storage, ..title });
    let console = console.map(|console| match console {
        Console::SeriesX => larp_hle::console::Console::SeriesX,
        Console::SeriesS => larp_hle::console::Console::SeriesS,
    });
    larp_hle::console::set(larp_hle::settings::console(console, &settings));
    println!("console        {}", larp_hle::console::current().name());
    larp_hle::ask_host_ray_tracing(larp_hle::settings::host_rt(&settings));
    // FAVELA: the settings the pipelines depend on, in the preparation's journal (the launcher's `prep-check`).
    larp_hle::prep::set_settings(
        larp_hle::prep::rt_word(larp_hle::settings::host_rt(&settings)),
        larp_hle::prep::console_word(larp_hle::console::current()),
    );
    println!("ray tracing    {}", if larp_hle::host_ray_tracing() { "by the card's RT cores" } else { "off" });
    larp_hle::cardmem::ask(card_budget);
    let dlls = larp_loader::load_title_dlls(image.info(), title_dir, &images, &wanted)?;
    for (name, dll) in &dlls {
        println!("title dll      {name} at {:#x}", dll.base());
        larp_hle::runtime::set_image_path(dll.base(), &title_dir.join(name));
    }

    let policy = match unimplemented {
        Unimplemented::Trap => UnimplementedPolicy::Trap,
        Unimplemented::Zero => UnimplementedPolicy::ReturnZero,
    };
    let with_dlls = WithTitleDlls {
        inner: &resolver,
        dlls: &dlls,
    };
    // The title's Bink exports go through the movie skipper when
    // LARP_SKIP_BINK / LARP_SKIP_INTRO ask for it (bound as before otherwise).
    let with_dlls = larp_hle::modules::bink::SkipMovies { inner: &with_dlls };
    let show = |name: &str, report: BindReport| {
        println!(
            "bound          {name}: {} hle, {} host, {} title, {} missing",
            report.hle,
            report.host,
            report.title,
            report.missing.len()
        );
        for m in &report.missing {
            println!("  missing      {}!{}", m.dll, m.symbol);
        }
    };
    for (name, dll) in &dlls {
        show(name, dll.bind_imports(&with_dlls, policy)?);
    }
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
    show(&exe_name, image.bind_imports(&with_dlls, policy)?);
    if !execute {
        println!("not executing (pass --execute to start the title)");
        return Ok(());
    }
    // Global illumination ultra's empty reflection ranges made finite (vodka #533, Nerr f73e22b;
    // LARP_GI_ULTRA_FIX=0: as shipped).
    // SAFETY: the verified image is mapped at its base and no title thread has started.
    unsafe { crate::gi_ultra::full_reflections(image.base(), image.info().size_of_image as usize) };
    // SAFETY: as above.
    unsafe { crate::gi_ultra::install(image.base(), image.info().size_of_image as usize) };
    // Native PlayStation button prompts (Cross / Circle / Square / Triangle / L1-R2 / Touchpad)
    // and PC Keyboard key-cap prompts:
    //   LARP_PROMPTS=auto (default): the pictures of what the player used last (key caps for
    //     a key, a click or a deliberate mouse move; PlayStation for a DualSense/DS4 over USB
    //     or Bluetooth; Xbox for another pad), as each of the title's screens loads them and,
    //     with the lookup hook (larpcity 69cb4e3), on the icons already on screen; before
    //     anything is pressed, PlayStation prompts if a DualSense/DS4 pad is connected, else
    //     Xbox for another pad, else key caps; LARP_PROMPTS_START (the same names; xbox) only
    //     before the host's pads are listed
    //   LARP_PROMPTS=playstation|ps|dualsense: force PlayStation prompts
    //   LARP_PROMPTS=keys|keycaps|keyboard|kb: force PC keyboard key-cap prompts
    //   LARP_PROMPTS=xbox: keep stock Xbox prompts
    {
        use larp_game::prompts::{self, hook::Wanted};
        // (The probe of the title's controls page, before the hooks it reads through.)
        if let Some(said) = prompts::sonda::start() {
            println!("controls page  {said}");
        }
        let named = std::env::var("LARP_PROMPTS").ok();
        let wanted: Option<(&str, Wanted)> = match named.as_deref().and_then(prompt_style) {
            Some(None) => None,
            Some(Some(prompts::Style::PlayStation)) => {
                Some(("PlayStation symbols", || Some(prompts::Style::PlayStation)))
            }
            Some(Some(_)) => Some(("Keyboard key caps", || Some(prompts::Style::KeyCaps))),
            None => Some(("of the device in use", prompts_in_use)),
        };
        if let (Some((label, wanted)), Some(b)) = (wanted, build) {
            use larp_hle::modules::gameinput::mnk;
            if let Some(keys) = mnk::prompt_keys() {
                prompts::use_bound_keys(keys);
                prompts::use_printed_letters(mnk::printed_letters());
                // B13: each seat's key caps (driving: W on the throttle).
                if let Some(seats) = mnk::seat_prompt_keys() {
                    prompts::use_seat_keys(seats);
                }
            }
            // SAFETY: the mapped and bound image of the build the offsets belong to, before
            // any title thread runs.
            match unsafe { prompts::hook::install(&image, b.key_prompts, wanted) } {
                Ok(()) => println!("prompts        {label}: hook placed"),
                Err(refused) => println!("prompts        {label}: {refused}"),
            }
        }
        larp_hle::modules::gameinput::install_dualsense_triggers();
    }
    // Which processors title threads run on, before anything starts one.
    larp_hle::modules::placement::start();
    // The settings file before the hooks that read it.
    larp_hle::settings::load(larp_hle::runtime::title().settings_file());
    // FAVELA: the splash screen, once the language is known and before the title has a window.
    larp_hle::splash::open();
    let series_s = larp_hle::console::current() == larp_hle::console::Console::SeriesS;
    let output = larp_hle::settings::requested_resolution();
    let back_buffers_fit = output.is_some_and(|res| crate::hooks::ui_pool_for_resolution(&hash, image.base(), series_s, res));
    if output.is_none() && crate::hooks::ui_plane_4k_asked() {
        // FAVELA: `LARP_UI_PLANE_4K=1` with the title's own saved size: says why the plane stays off.
        crate::hooks::ui_plane_4k(image.base(), series_s, None, 0);
    }
    larp_hle::modules::kernel::report_host_aborts();
    larp_hle::runtime::use_console_timers();
    // Every thread's stack when the title stops for good (the stall observer).
    larp_hle::modules::d3d12x::stacks_at_stall(larp_loader::dump_stacks);
    #[cfg(feature = "diagnostics")]
    diagnostics();
    // SAFETY: the mapped title image; no title thread runs yet. (`LARP_EXIT_ITEM_PROBE=1`: the title's code
    // the pause list's analysis asked for, dumped before the hooks that follow; `pause_sair::install`
    // names what they changed in it.)
    unsafe { larp_hle::pause_sair::probe_before_hooks(image.base()) };
    // Before any hook: it aims the title's instructions at moved arrays, and a detour's copy of some would not follow.
    crate::subrender::recording_threads(&hash, image.base());
    // FAVELA: off unless asked for (`LARP_RECORD_ORDER`).
    crate::record_order::install(&hash, image.base());
    // FAVELA: on unless switched off (`LARP_RT_LIST_PREFETCH=0`).
    crate::list_prefetch::install(&hash, image.base());
    bvh_builder(&image, &hash)?;
    crate::hooks::constant_uploads(&hash, image.base());
    crate::hooks::fence_wait(&hash, image.base());
    crate::hooks::audio_mix_unlock(&hash, image.base());
    // FAVELA: both off unless asked for (`LARP_ALLOC16_RACE_FIX`, `LARP_ALLOC16_WATCH`).
    crate::alloc16::install(&hash, image.base());
    // FAVELA: reads only, off unless asked for (`LARP_SCENE_QUEUE_WATCH`).
    // SAFETY: the mapped title image, never unmapped.
    unsafe { crate::scene_queue::install(image.base(), image.info().size_of_image as usize) };
    // FAVELA: stops and freezes of the title's own in crowded scenes, each with a switch of its own.
    // SAFETY: as above; no title thread runs yet.
    unsafe { crate::guards::install(&hash, image.base(), image.info().size_of_image as usize) };
    let pools_enlarged = crate::hooks::capacities(&hash, image.base());
    // 13/12, Series S DLAA (vodka bc10254c): the render pools and the back buffers' block all patched for
    // the output this run asks for, the upscaler may render natively there (larp_gpu::dlss::native_allowed).
    if series_s && pools_enlarged && back_buffers_fit && let Some((w, h)) = output {
        larp_hle::dlss::series_s_native_ready(w, h);
    }
    crate::pieces::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::stream_pager(&hash, image.base(), stream_budget.map(|mb| mb << 20)).map_err(anyhow::Error::msg)?;
    crate::mips::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::streamed_final(&hash, image.base());
    crate::hooks::render_phases(&hash, image.base());
    crate::hooks::render_phases_create(&hash, image.base());
    crate::hooks::scenes(&hash, image.base());
    crate::hooks::dualsense_audio(&hash, image.base());
    crate::hooks::reflex(&hash, image.base());
    crate::hooks::mods(&hash, image.base());
    crate::hooks::global_tables(&hash, image.base());
    crate::hooks::descriptor_tables(&hash, image.base());
    crate::hooks::wcheap_final(&hash, image.base());
    dlss(&hash, &image)?;
    crate::hooks::view_pool_free(&hash, image.base());
    crate::hooks::reflection_tiles(&hash, image.base());
    crate::hooks::stream_band_choice(&hash, image.base());
    crate::hooks::settings(&hash, image.base());
    crate::hooks::lod_scale(&hash, image.base());
    crate::hooks::rain_height_range(&hash, image.base());
    // FAVELA: off unless asked for (`LARP_RAIN_FIX`).
    crate::rain::install(&hash, image.base(), image.info().size_of_image as usize);
    crate::copyback::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::tex_jobs(&hash, image.base());
    #[cfg(feature = "diagnostics")]
    crate::hooks::mip_counts(&hash, image.base());
    // FAVELA: off unless asked for (`LARP_VOZ_SONDA`, `LARP_VOZ_IA`).
    crate::hooks::voz(&hash, image.base());
    #[cfg(feature = "diagnostics")]
    crate::hooks::speech(&hash, image.base());
    crate::hooks::video_planes(&hash, image.base());
    crate::heap_events::heap_events(&hash, image.base());
    // Mouse and keyboard (`LARP_MNK=1`): the mouse camera hook, before the title runs.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::mousehook::install(image.base()) };
    // FAVELA: the title's own first-person view (`first_person`, off by default; Configurações >
    // Tela > Motor FAVELA, F10 > Mecânicas, `LARP_FIRST_PERSON`), after the settings were read.
    crate::hooks::first_person(&hash, image.base());
    // FAVELA: the crowd's and the traffic's density (`crowd_density`, `traffic_density`, F10 >
    // Geometria): detoured only for a group not at 100% (the game's own) now, after the settings
    // were read.
    crate::hooks::population(&hash, image.base());
    // SAFETY: as above. (FAVELA: the gameplay mechanics of F10 > Mecânicas, each at the game's own
    // by default: the field of view, the vehicle camera's auto-center, no cinema bars; build
    // 1.0.2.1 only, every place compared first. After the settings were read.)
    unsafe { larp_hle::mechanics::install(&hash, image.base()) };
    // SAFETY: as above. ("Sair do jogo" in the title's pause menu; `LARP_EXIT_ITEM=0`: off.)
    unsafe { larp_hle::exit_item::install(image.base()) };
    // SAFETY: as above. (The title's options menu, after the settings were read: `LARP_MENU_JOGO_PROBE=1`
    // reads and logs; `LARP_MENU_JOGO_TEXT=1` wraps the title's lookup of texts; the row "Sair do jogo"
    // in Configurações > Tela > Motor FAVELA, with its texts, unless `LARP_MENU_JOGO_SAIR=0`.)
    unsafe { larp_hle::menu_jogo::install(image.base()) };
    // SAFETY: as above. (FAVELA: the subtitles read aloud, `subtitle_reader` or `LARP_LEITOR`, and
    // their probe, `LARP_LEGENDA_SONDA=1`; nothing is placed with the three off.)
    unsafe { larp_hle::voz::instala_leitor(image.base()) };
    // SAFETY: as above. ("Sair do jogo" under Configurações in the pause menu's list, after the
    // options menu's probe saw the image as it was: `LARP_PAUSE_SAIR` unset or `probe` only logs,
    // `lista` adds the entry only at the builder `LARP_PAUSE_SAIR_RET` names, `loja` ends on Loja
    // chosen at two openings, `0` off.)
    unsafe { larp_hle::pause_sair::install(image.base()) };
    let late = LateDlls {
        host: resolver.host.clone(),
        title_dir: title_dir.to_owned(),
        cache_dir: images,
        policy,
        mapped: std::sync::Mutex::new(dlls.clone()),
        lock: LoaderLock::default(),
    };
    larp_hle::runtime::set_title_dll_loader(Box::new(move |file| {
        late.load(file, show).map_err(|e| format!("{e:#}"))
    }));
    // FAVELA: no title code runs on a PC whose card cannot be the host device.
    check_card();
    // FAVELA: `LARP_PREP_ONLY=1`, the launcher's preparation of the shaders: its status file and watch.
    larp_hle::prep_only::start();
    // Start only after setup succeeds, immediately before title code can run.
    // The guard joins its worker before the mapped image is released.
    let _title_watchdog = quiet_title_watchdog(image.base(), &original_hash);
    // SAFETY: imports are bound; from here on we run title code.
    let main = unsafe { image.clone().spawn_main(dlls, larp_hle::modules::placement::title_thread)? };
    let code = main
        .join()
        .map_err(|_| anyhow::anyhow!("title main thread panicked"))??;
    drop(_title_watchdog);
    if larp_hle::modules::gameinput::stop_playstation_rumble() {
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    println!("title exited with {code}");
    Ok(())
}

/// FAVELA: the sentence for a game executable of a build the engine does not know.
fn unknown_build(exe: &Path, hash: &str) -> String {
    let known: Vec<String> = larp_game::KNOWN_BUILDS
        .iter()
        .map(|b| format!("{} (BLAKE3 {}...)", b.label, &b.blake3[..16]))
        .collect();
    format!(
        "o executável do jogo ({}) não é uma versão que o FAVELA conhece: o BLAKE3 dele é {hash}, e o FAVELA \
         roda só {}. Use o dump da versão certa do jogo.",
        exe.display(),
        known.join(", ")
    )
}

/// FAVELA: stops the engine, with its reason ([`larp_loader::erro`]), on a PC where the
/// host device cannot be made (no D3D12 device, or none with enhanced barriers), before
/// any title code runs: else the title would start and find no device.
fn check_card() {
    use larp_hle::HostCheck;
    use larp_loader::erro::{self, Code};
    match larp_hle::check_host_device() {
        HostCheck::Ready { adapter, vram_mb } => {
            println!("card           {adapter} ({vram_mb} MB): D3D12 with enhanced barriers")
        }
        HostCheck::Skipped(why) => println!("card           not checked before the title ({why})"),
        HostCheck::NoDevice(error) => {
            let runtime = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join("D3D12").join("D3D12Core.dll")));
            let missing = match runtime {
                Some(file) if !file.is_file() => format!(
                    "Falta {} (o runtime D3D12 que vai junto com o motor): reinstale o FAVELA. ",
                    file.display()
                ),
                _ => String::new(),
            };
            erro::stop(
                Code::SemD3d12,
                &format!(
                    "nenhuma placa de vídeo criou um dispositivo D3D12 ({error}). {missing}Atualize o driver da \
                     placa de vídeo e confira se o Windows põe o motor na placa dedicada."
                ),
            );
        }
        HostCheck::NoEnhancedBarriers(lacking) => erro::stop(
            Code::SemBarreiras,
            &format!(
                "a placa de vídeo não tem as enhanced barriers do D3D12, que o motor exige ({lacking}). \
                 Atualize o driver da placa de vídeo e o Windows; placas antigas demais não servem."
            ),
        ),
    }
}

/// The style a name of `LARP_PROMPTS` gives; `None` inside for the title's
/// own pictures, and outside for a name that gives none (`auto`).
fn prompt_style(name: &str) -> Option<Option<larp_game::prompts::Style>> {
    use larp_game::prompts::Style;
    match name.trim().to_ascii_lowercase().as_str() {
        "xbox" => Some(None),
        "playstation" | "ps" | "dualsense" => Some(Some(Style::PlayStation)),
        "keys" | "keycaps" | "keyboard" | "kb" => Some(Some(Style::KeyCaps)),
        _ => None,
    }
}

/// The button pictures of what the player used last (`LARP_PROMPTS=auto`).
/// Asked at every load of the icon movie and, by the icons on screen, every
/// frame (`larp_game::prompts::hook`): one atomic read once anything is used.
fn prompts_in_use() -> Option<larp_game::prompts::Style> {
    prompts_for(larp_hle::modules::gameinput::last_used(), prompts_at_start)
}

/// The pictures for the device `used`: key caps for the keyboard and the
/// mouse, PlayStation symbols for a DualSense or DualShock 4 (native HID or
/// SDL, USB or Bluetooth), the title's Xbox pictures for any other pad;
/// `at_start` until anything is used.
fn prompts_for(
    used: larp_hle::modules::gameinput::Used,
    at_start: impl FnOnce() -> Option<larp_game::prompts::Style>,
) -> Option<larp_game::prompts::Style> {
    use larp_game::prompts::Style;
    use larp_hle::modules::gameinput::Used;
    match used {
        Used::PlayStation => Some(Style::PlayStation),
        Used::Pad => None,
        Used::Keys => Some(Style::KeyCaps),
        Used::Nothing => at_start(),
    }
}

/// Before anything is pressed: PlayStation prompts if a DualSense/DS4 pad is
/// connected, else the pictures of another connected pad (Xbox), else the key
/// caps (`gameinput::device_at_start`); `LARP_PROMPTS_START` only while the
/// host's pads are not listed yet. Looking for the pad lists the HID
/// devices, too slow for every frame: once here, then, while none is found
/// and nothing is used, every 2 s on a thread of its own (a pad turned on
/// after the start, or one SDL lists later); a pad found stays found.
fn prompts_at_start() -> Option<larp_game::prompts::Style> {
    use larp_game::prompts::Style;
    use larp_hle::modules::gameinput::{Used, last_used, playstation_pad_present};
    use std::sync::atomic::{AtomicBool, Ordering};
    static FOUND: AtomicBool = AtomicBool::new(false);
    static LOOK: std::sync::Once = std::sync::Once::new();
    static START: std::sync::OnceLock<Option<Style>> = std::sync::OnceLock::new();
    LOOK.call_once(|| {
        if playstation_pad_present() {
            FOUND.store(true, Ordering::Relaxed);
            return;
        }
        let looking = std::thread::Builder::new().name("prompts-pad-look".into()).spawn(|| {
            while last_used() == Used::Nothing {
                std::thread::sleep(std::time::Duration::from_secs(2));
                if playstation_pad_present() {
                    FOUND.store(true, Ordering::Relaxed);
                    tracing::info!("prompts: a PlayStation pad is connected now, its pictures until something is used");
                    return;
                }
            }
        });
        if let Err(e) = looking {
            tracing::warn!("prompts: cannot look for a PlayStation pad again ({e}); the start style stays");
        }
    });
    // FAVELA (12/12): with no PlayStation pad, another pad's pictures, or the key caps with no
    // pad at all; `LARP_PROMPTS_START` only before the host's pads are listed. The HUD loads its
    // button pictures once, under the loading screen, and its hints keep them all run: the
    // launcher's fixed `playstation` gave an Xbox pad and the keyboard PlayStation hints.
    let at_start = larp_hle::modules::gameinput::device_at_start(FOUND.load(Ordering::Relaxed));
    // Said when it changes: the proof of what the HUD's hints were given.
    static SAID: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);
    let code = at_start.map_or(u8::MAX - 1, |used| used as u8);
    if SAID.swap(code, Ordering::Relaxed) != code {
        tracing::info!(device = ?at_start, "prompts: nothing used yet, the pictures of the device connected (None: LARP_PROMPTS_START)");
    }
    match at_start {
        Some(used) => prompts_for(used, || None),
        None => *START.get_or_init(|| std::env::var("LARP_PROMPTS_START").ok().as_deref().and_then(prompt_style).flatten()),
    }
}

/// The folder compiled pipelines are kept in: `LARP_PIPELINE_CACHE_DIR`,
/// else `pipeline_cache_dir` of the title's settings file (read here, before
/// the title starts), else the cache's `pipelines`. A folder asked for that
/// is inside the source tree or cannot be made is said once, and the
/// cache's is used.
pub(crate) fn pipelines_dir(cfg: &larp_core::Config, settings: &Path) -> Result<std::path::PathBuf> {
    use larp_core::config::{PipelinesFrom, cache_dir_at, pipelines_override};
    let setting = larp_hle::settings::layer_value(settings, "pipeline_cache_dir");
    let env = std::env::var_os("LARP_PIPELINE_CACHE_DIR");
    if let Some((dir, from)) = pipelines_override(env.as_deref(), setting.as_deref()) {
        let by = match from {
            PipelinesFrom::Env => "LARP_PIPELINE_CACHE_DIR".to_owned(),
            PipelinesFrom::Settings => format!("pipeline_cache_dir in {}", settings.display()),
        };
        match cache_dir_at(&dir) {
            Ok(dir) => {
                let fixed = from == PipelinesFrom::Env && pipelines_override(None, setting.as_deref()).is_some();
                println!(
                    "pipelines      kept in {} (from {by}){}",
                    dir.display(),
                    if fixed { "; fixed by the environment: pipeline_cache_dir (LARP_PIPELINE_CACHE_DIR)" } else { "" }
                );
                return Ok(dir);
            }
            Err(e) => tracing::warn!(
                "pipeline cache: {} (from {by}) cannot be used ({e:#}); the cache's pipelines folder is used",
                dir.display()
            ),
        }
    }
    cfg.cache_subdir("pipelines")
}

fn keep_graphics_pipelines(env: Option<&std::ffi::OsStr>, setting: Option<&str>) -> bool {
    env.map_or(setting == Some("on"), |value| value == "1")
}

#[cfg(test)]
mod order_tests {
    /// FAVELA (22/12): the F10's line that turns the PC's rules off did nothing while something
    /// asked for them before it was a variable: whatever is read first holds for the run.
    #[test]
    fn the_f10s_switches_are_variables_before_the_processors_are_read() {
        let run = include_str!("run.rs");
        let at = |what: &str| run.find(what).unwrap_or_else(|| panic!("{what}"));
        let set = at("larp_hle::settings::apply_experiments(&settings)");
        let read = at("larp_loader::configure_instructions();");
        assert!(set < read && read < at("larp_loader::load(&prepared"));
        assert!(!run[..set].contains("pc_rules") && !run[..set].contains("asked_by_pc"));
        // What runs before both reads no switch of the instructions.
        assert!(!include_str!("../../../crates/larp-loader/src/crash.rs").contains("configure("));
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::{prompt_style, prompts_for};
    use larp_game::prompts::Style;
    use larp_hle::modules::gameinput::Used;

    #[test]
    fn the_prompts_follow_the_last_device_used() {
        for at_start in [None, Some(Style::KeyCaps), Some(Style::PlayStation)] {
            assert_eq!(prompts_for(Used::Nothing, || at_start), at_start, "nothing used yet");
            assert_eq!(prompts_for(Used::Keys, || at_start), Some(Style::KeyCaps));
            // The DualSense over Bluetooth read by SDL counts as this too.
            assert_eq!(prompts_for(Used::PlayStation, || at_start), Some(Style::PlayStation));
            // An Xbox pad: the title's own pictures, whatever was at start.
            assert_eq!(prompts_for(Used::Pad, || at_start), None);
        }
    }

    #[test]
    fn a_named_style_is_kept_and_any_other_name_follows_the_device() {
        assert_eq!(prompt_style("xbox"), Some(None));
        assert_eq!(prompt_style(" DualSense "), Some(Some(Style::PlayStation)));
        assert_eq!(prompt_style("keys"), Some(Some(Style::KeyCaps)));
        assert_eq!(prompt_style("auto"), None);
        assert_eq!(prompt_style(""), None);
    }
}

#[cfg(test)]
mod pipeline_residency_tests {
    use super::keep_graphics_pipelines;
    use std::ffi::OsStr;

    #[test]
    fn residency_is_opt_in_and_environment_overrides_the_settings_file() {
        assert!(!keep_graphics_pipelines(None, None));
        assert!(!keep_graphics_pipelines(None, Some("default")));
        assert!(!keep_graphics_pipelines(None, Some("off")));
        assert!(keep_graphics_pipelines(None, Some("on")));
        assert!(keep_graphics_pipelines(Some(OsStr::new("1")), Some("off")));
        assert!(!keep_graphics_pipelines(Some(OsStr::new("0")), Some("on")));
        assert!(!keep_graphics_pipelines(Some(OsStr::new("invalid")), Some("on")));
    }
}

/// The title's calls into the console's ray-tracing structure builder
/// (`XboxBvhBuilder.dll`) go to `larp_gpu::bvh`, which answers the prebuild with the host's
/// sizes and the build, rehydrate and copy calls with host structures alone (the prebuild with
/// the DLL's own when the host has no ray tracing), and the title's structure memory is the
/// layer's buffers (`crate::hooks::bvh_memory`). Only if all four imports are there and both
/// memory functions are detoured; else no import is touched (a detour placed runs the function
/// as it was), and nothing builds the title's structures.
fn bvh_builder(image: &larp_loader::LoadedImage, hash: &str) -> Result<()> {
    use larp_hle::bvh;
    const DLL: &str = "xboxbvhbuilder";
    const PREBUILD: &str = "?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@";
    let imports = [
        (PREBUILD, bvh::prebuild as *const () as usize),
        ("?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::build as *const () as usize),
        ("?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::rehydrate as *const () as usize),
        ("?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@", bvh::copy as *const () as usize),
    ];
    // All four first: one missing, or bound to nothing (the prebuild's is called without host
    // ray tracing), leaves every slot as it was.
    let bound = |symbol: &str| image.bound_import(DLL, symbol).is_some_and(|(_, at)| at != 0);
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| !bound(symbol)) {
        tracing::warn!("hook: none for the ray-tracing structure builder: no bound import {missing}");
        return Ok(());
    }
    if !crate::hooks::bvh_memory(hash, image.base()) {
        tracing::warn!("hook: none for the ray-tracing structure builder: its structure memory's functions are not detoured");
        return Ok(());
    }
    let mut console_prebuild = 0;
    for (symbol, entry) in imports {
        let original = image.hook_import(DLL, symbol, entry)?;
        if symbol == PREBUILD {
            console_prebuild = original.unwrap_or(0);
        }
        tracing::debug!("hook: {symbol} (host ray tracing)");
    }
    bvh::now_hooked(console_prebuild);
    Ok(())
}

/// Unless `LARP_UPSCALER=off`: the title's FidelityFX upscaler is answered
/// by DLSS or FSR (`larp_gpu::dlss`, `larp_gpu::fsr`): the four
/// FidelityFX imports go to the layer and the title's upscaler pick is
/// detoured to the FidelityFX path. Everything is checked first (the build's
/// hooks, the imports, NGX and AMD's runtime on the host device); each of
/// the two missing is said, and with neither the title is left as it is.
fn dlss(hash: &str, image: &larp_loader::LoadedImage) -> Result<()> {
    use larp_hle::dlss;
    if !dlss::wanted() {
        return Ok(());
    }
    let not_used = |why: &str| {
        println!("dlss           not used: {why}");
        dlss::not_used(why);
    };
    const DLL: &str = "amd_fidelityfx_loader_xbox";
    let Some(mode) = larp_game::hooks::hooks(hash).and_then(|h| h.upscaler_mode) else {
        not_used("no hooks for this build (the upscaler's pick)");
        return Ok(());
    };
    let imports = [
        ("ffxCreateContext", dlss::create_context as *const () as usize),
        ("ffxDestroyContext", dlss::destroy_context as *const () as usize),
        ("ffxDispatch", dlss::dispatch as *const () as usize),
        ("ffxQuery", dlss::query as *const () as usize),
    ];
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| image.bound_import(DLL, symbol).is_none()) {
        not_used(&format!("no import {missing}"));
        return Ok(());
    }
    // Each upscaler readied by itself: one missing leaves the other.
    let mut ready = false;
    for (upscaler, name, prepared) in [(dlss::DLSS, "DLSS", dlss::prepare()), (dlss::FSR, "FSR", larp_hle::fsr::prepare())] {
        match prepared {
            Ok(line) => {
                println!("dlss           {name}: {line}");
                ready = true;
            }
            Err(why) => {
                println!("dlss           {name} not there: {why}");
                dlss::missing(upscaler, &why);
            }
        }
    }
    // FAVELA (14/12): Intel XeSS, only looked for here: its library is loaded
    // when XeSS is first asked for (`larp_gpu::xess::ready`), so a run that
    // never picks it never touches it. Missing, the upscaler asked before it
    // answers where it is asked for.
    match larp_hle::xess::available() {
        Ok(path) => {
            println!("dlss           XeSS: {path} (loaded when asked for)");
            ready = true;
        }
        Err(why) => {
            println!("dlss           XeSS not there: {why}");
            dlss::missing(dlss::XESS, &why);
        }
    }
    if !ready {
        not_used("neither DLSS, FSR nor XeSS is there");
        // The title's own upscaler still takes native (its TAA at the
        // output's size), at the start only: no frame reset is hooked.
        if crate::hooks::own_scale(image.base(), &mode) {
            dlss::take_now();
        }
        return Ok(());
    }
    // The imports first: only the FidelityFX path calls them, and it is not
    // taken until the pick is detoured. The console's FidelityFX code is
    // never called.
    for (symbol, entry) in imports {
        image.hook_import(DLL, symbol, entry)?;
        tracing::debug!("hook: {symbol} (LARP_UPSCALER)");
    }
    if crate::hooks::upscaler_mode(image.base(), &mode) {
        // Frame generation goes by the upscaler dispatch's inputs.
        crate::hooks::camera_source(hash, image.base());
        // Each generator's answer: NGX's where DLSS's prepare made it
        // ready, AMD's where its runtime loads (`larp_hle::ffx::prepare`).
        for line in larp_hle::dlssfg::prepare() {
            println!("dlss           {line}");
        }
    }
    Ok(())
}

/// The debugging aids (README): scheduled stack dumps.
#[cfg(feature = "diagnostics")]
fn diagnostics() {
    larp_loader::dump_stacks_on_schedule();
    larp_hle::modules::audio::timing_probe();
}

/// DLLs the host or our runtime provide are never taken from the title.
fn title_dll(host: &larp_hle::HostPolicy, dll: &str) -> bool {
    !host.allows(dll) && !larp_hle::registry().iter().any(|m| m.serves(dll))
}

/// Title DLLs the title loads itself (`LoadLibrary`) that nothing imports,
/// e.g. The title's upscaler behind its FidelityFX loader.
struct LateDlls {
    host: larp_hle::HostPolicy,
    title_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
    policy: larp_loader::UnimplementedPolicy,
    /// Every title DLL mapped so far, to bind new ones against.
    mapped: std::sync::Mutex<Vec<(String, larp_loader::LoadedImage)>>,
    lock: LoaderLock,
}

impl LateDlls {
    /// Every `LoadLibrary` of the title comes here first. Returns a title
    /// image called `file`, mapping it and the title DLLs it needs first,
    /// binding them and running their `DllMain` on the calling thread, as
    /// the Windows loader would; `None` if `file` is no title image.
    fn load(
        &self,
        file: &str,
        show: impl Fn(&str, larp_loader::BindReport),
    ) -> Result<Option<usize>> {
        use larp_hle::runtime::{forget_image, image_named, set_image_path};
        // Waits while another thread initialises a DLL; a `DllMain` that
        // loads another DLL re-enters.
        self.lock.hold(|| {
            if let Some(base) = image_named(file) {
                return Ok(Some(base));
            }
            let new = {
                let mut mapped = self.mapped.lock().unwrap_or_else(|e| e.into_inner());
                let wanted = |dll: &str| title_dll(&self.host, dll) && image_named(dll).is_none();
                let new = larp_loader::load_title_dll(
                    file,
                    &self.title_dir,
                    &self.cache_dir,
                    &wanted,
                )?;
                let hle = larp_hle::HleResolver::new(self.host.clone());
                let old = larp_loader::WithTitleDlls {
                    inner: &hle,
                    dlls: &mapped,
                };
                let resolver = larp_loader::WithTitleDlls {
                    inner: &old,
                    dlls: &new,
                };
                // As at startup: Bink imports of DLLs loaded later too.
                let resolver = larp_hle::modules::bink::SkipMovies { inner: &resolver };
                for (name, dll) in &new {
                    println!(
                        "title dll      {name} at {:#x} (loaded by the title)",
                        dll.base()
                    );
                    show(name, dll.bind_imports(&resolver, self.policy)?);
                    set_image_path(dll.base(), &self.title_dir.join(name));
                }
                // Visible before their `DllMain`s run, which may load more.
                mapped.extend(new.iter().cloned());
                new
            };
            let failed = new.iter().enumerate().find_map(|(i, (name, dll))| {
                // SAFETY: bound above, dependencies attached first.
                let attached = unsafe { dll.attach() };
                attached
                    .err()
                    .map(|e| (i, e.context(format!("attaching {name}"))))
            });
            let Some((i, error)) = failed else {
                return Ok(new.last().map(|(_, dll)| dll.base()));
            };
            // As `LoadLibrary` does when a `DllMain` fails: detach what this
            // load attached (the failed one too) and unmap all of it.
            let bases: Vec<_> = new.iter().map(|(_, d)| d.base()).collect();
            self.mapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, d)| !bases.contains(&d.base()));
            for (_, done) in new[..=i].iter().rev() {
                // SAFETY: attached (or failing to) on this thread just now.
                unsafe { done.detach() };
            }
            for (_, dll) in new {
                forget_image(dll.base());
                // SAFETY: detached, and no title code holds it yet.
                unsafe { dll.unload() };
            }
            Err(error)
        })
    }
}

/// The Windows loader lock's shape: one thread at a time, re-entered by
/// the thread that holds it.
#[derive(Default)]
struct LoaderLock {
    owner: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    free: std::sync::Condvar,
}

impl LoaderLock {
    fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let me = std::thread::current().id();
        let lock = || self.owner.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut owner = lock();
            while owner.0.is_some_and(|o| o != me) {
                owner = self.free.wait(owner).unwrap_or_else(|e| e.into_inner());
            }
            *owner = (Some(me), owner.1 + 1);
        }
        let result = f();
        let mut owner = lock();
        owner.1 -= 1;
        if owner.1 == 0 {
            owner.0 = None;
            self.free.notify_one();
        }
        result
    }
}

/// `LARP_TITLE_WATCHDOG=0`: the title's watchdog is told to quit. It ends
/// the process when its heartbeat has not changed for 30 one-second ticks,
/// by writing to address 0 (`+0x23cf683`, which reads as a crash); larp
/// feeds the heartbeat while a draw waits for its pipeline, but a stall
/// elsewhere (stream-in, a long driver call) still trips it. In
/// VIctory-NVIDIA every run on an RTX 5060 Laptop that ended at
/// `+0x23cf683` had stood 30 s with its frames stopped first. The flag is
/// set again every half second, as the title may clear it while it starts.
/// Off by default: with it a real hang stays a hang instead of ending.
struct QuietTitleWatchdog {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for QuietTitleWatchdog {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(worker) = self.worker.take() {
            // Wake the worker immediately; joining guarantees it can no longer
            // touch the mapped image when run returns and drops it.
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

fn quiet_title_watchdog(base: usize, hash: &blake3::Hash) -> Option<QuietTitleWatchdog> {
    if !std::env::var("LARP_TITLE_WATCHDOG").is_ok_and(|v| v.trim() == "0") {
        return None;
    }
    let Some(flag) = larp_loader::watchdog_quit_flag(base, hash) else {
        eprintln!(
            "LARP_TITLE_WATCHDOG=0: the title's watchdog is not where it is in 1.0.2.1; left alone"
        );
        return None;
    };
    eprintln!("LARP_TITLE_WATCHDOG=0: the title's 30 s watchdog is told to quit");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_stop = std::sync::Arc::clone(&stop);
    let worker = std::thread::Builder::new()
        .name("larp-watchdog-off".to_owned())
        .spawn(move || {
            // SAFETY: the guard joins this worker before the mapped image is
            // dropped, so this writable byte remains valid for the worker's life.
            let byte = unsafe { &*(flag as *const std::sync::atomic::AtomicU8) };
            while !worker_stop.load(std::sync::atomic::Ordering::Acquire) {
                byte.fetch_or(1, std::sync::atomic::Ordering::SeqCst);
                std::thread::park_timeout(std::time::Duration::from_millis(500));
            }
        });
    match worker {
        Ok(worker) => Some(QuietTitleWatchdog {
            stop,
            worker: Some(worker),
        }),
        Err(error) => {
            eprintln!(
                "LARP_TITLE_WATCHDOG=0: the title's watchdog could not be told to quit: {error}"
            );
            None
        }
    }
}

#[cfg(test)]
mod quiet_title_watchdog_tests {
    use super::QuietTitleWatchdog;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn dropping_the_guard_stops_and_joins_its_worker() {
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker_finished = Arc::clone(&finished);
        let worker = std::thread::spawn(move || {
            while !worker_stop.load(Ordering::Acquire) {
                std::thread::park();
            }
            worker_finished.store(true, Ordering::Release);
        });

        drop(QuietTitleWatchdog {
            stop,
            worker: Some(worker),
        });
        assert!(finished.load(Ordering::Acquire));
    }
}
