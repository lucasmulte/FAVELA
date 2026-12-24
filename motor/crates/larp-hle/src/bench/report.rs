//! What the benchmark's result says beside the scenes (FAVELA 20/12, result
//! version 2): the picture as it ran, the settings as they ran with their
//! fingerprints, whether the result may be compared with another's and what
//! the reader must know of it, and the last screen's words. Pure but for
//! what it is given and the monitor's rate.

use larp_gpu::achievements::json::quote;
use larp_gpu::bench::Facts;
use larp_gpu::bench_panel::{self as panel, number, said};

use super::meters::Usage;
use super::stats::{SURE_LOW_01, SURE_LOW_1, Stats};
use crate::settings::BenchValue;

/// The options that change when the frames come, not what they show.
const OF_TIME: [&str; 16] = [
    "frame_rate",
    "desired_fps",
    "sync_interval",
    "frame_generation",
    "frame_generation_target",
    "frame_generation_backend",
    "frame_generator",
    "reflex",
    "reflex_sleep_limit",
    "anti_lag",
    "anti_lag_max_fps",
    "xell",
    "frame_warp",
    "async_compute_enabled",
    "transfer_queues_enabled",
    "vram_trim",
];

/// The first sixteen digits of the SHA-256 of `key=value` lines in the keys' ASCII order.
fn fingerprint(lines: &[(&str, &str)]) -> String {
    let mut lines = lines.to_vec();
    lines.sort_unstable();
    let text = lines.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n");
    super::sha::hex(text.as_bytes())[..16].to_owned()
}

fn object(lines: &[(&str, &str)]) -> String {
    format!("{{{}}}", lines.iter().map(|(k, v)| format!("{}:{}", quote(k), quote(v))).collect::<Vec<_>>().join(","))
}

/// The result's `ajustes`: the options of the picture and those of its time, each group with its
/// fingerprint; and, of the ones left to the title, what its own settings say.
pub fn settings_json(values: &[BenchValue]) -> String {
    let group = |time: bool| -> Vec<(&str, &str)> { values.iter().filter(|v| OF_TIME.contains(&v.key) == time).map(|v| (v.key, v.text.as_str())).collect() };
    let (picture, time) = (group(false), group(true));
    let title: Vec<(&str, &str)> = values.iter().filter_map(|v| Some((v.key, v.title.as_deref()?))).collect();
    format!(
        "{{\"imagem\":{},\"tempo\":{},\"imagem_sha\":{},\"tempo_sha\":{},\"do_jogo\":{},\"do_jogo_sha\":{}}}",
        object(&picture),
        object(&time),
        quote(&fingerprint(&picture)),
        quote(&fingerprint(&time)),
        object(&title),
        quote(&fingerprint(&title))
    )
}

fn text_of<'a>(values: &'a [BenchValue], key: &str) -> Option<&'a str> {
    values.iter().find(|v| v.key == key).map(|v| v.text.as_str())
}

/// The frame limit that ran, if one did.
pub fn limit_fps(values: &[BenchValue]) -> Option<f64> {
    let v = values.iter().find(|v| v.key == "frame_rate")?;
    let text = if v.text == "default" { v.title.as_deref()? } else { v.text.as_str() };
    text.parse::<f64>().ok().filter(|f| *f > 0.0 && *f < f64::from(larp_game::settings::FRAME_RATE_MOST))
}

/// The refresh rate of the monitor the window in front is on.
pub fn refresh_hz() -> Option<u32> {
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: plain queries that fill structures of ours with their sizes in them.
    unsafe {
        let mut m: MONITORINFOEXW = std::mem::zeroed();
        m.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY), (&raw mut m).cast()) == 0 {
            return None;
        }
        let mut d: DEVMODEW = std::mem::zeroed();
        d.dmSize = size_of::<DEVMODEW>() as u16;
        (EnumDisplaySettingsW(m.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut d) != 0).then_some(d.dmDisplayFrequency).filter(|&hz| hz > 1)
    }
}

fn word(v: Option<&str>) -> String {
    v.map_or("null".into(), quote)
}

fn size_json(s: Option<(u32, u32)>) -> String {
    s.filter(|s| s.0 != 0 && s.1 != 0).map_or("null".into(), |(w, h)| format!("[{w},{h}]"))
}

/// The result's `imagem`. `shown_each`: the frames shown for each real one, as measured.
pub fn picture_json(f: &Facts, values: &[BenchValue], varied: bool, shown_each: Option<f64>, hz: Option<u32>) -> String {
    let asked = text_of(values, "frame_generation").filter(|t| *t != "default" && *t != "off");
    let generation = match (f.generator, asked) {
        (None, None) => "null".to_owned(),
        (g, asked) => format!(
            "{{\"gerador\":{},\"pedida\":{},\"multiplicador_medido\":{}}}",
            word(g),
            word(asked),
            shown_each.map_or("null".into(), |m| format!("{m:.2}"))
        ),
    };
    let mode = text_of(values, "upscaler_mode").map(|m| if m == "default" { "performance" } else { m }).filter(|_| f.upscaler != "game");
    // FAVELA (23/12): the preset the driver runs in place of the one asked, where the run looks (`LARP_DLSS_SAY_MODEL`).
    let model = larp_gpu::dlss::driver_model()
        .or_else(|| std::env::var("LARP_DLSS_PRESET").ok().map(|m| m.trim().to_owned()))
        .filter(|m| !m.is_empty() && f.upscaler == "dlss");
    format!(
        "{{\"saida\":{},\"interna\":{},\"interna_variou\":{varied},\"modo_tela\":{},\"hz\":{},\"hdr\":{},\"rt\":{},\"upscaler\":{},\"upscaler_modo\":{},\
         \"upscaler_modelo\":{},\"ray_reconstruction\":{},\"geracao\":{generation},\"limite_fps\":{},\"sync_interval\":{},\"reflex\":{},\"perfil\":{}}}",
        size_json(Some(f.output)),
        size_json(f.render),
        quote(larp_gpu::display_mode::mode_word()),
        hz.map_or("null".into(), |h| h.to_string()),
        f.hdr,
        quote(f.rays),
        quote(f.upscaler),
        word(mode),
        word(model.as_deref()),
        f.reconstruction,
        limit_fps(values).map_or("null".into(), |l| format!("{l}")),
        f.sync,
        word(text_of(values, "reflex").map(|r| if r == "default" { "on" } else { r })),
        word(crate::settings::profile().map(|p| p.name()))
    )
}

/// What decides whether the result may be compared.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub revision: String,
    /// The route is not one inside the program.
    pub foreign: bool,
    pub cancelled: bool,
    /// Every scene of the route counts.
    pub whole: bool,
    /// Seconds measured in all, and the route's.
    pub measured_s: f64,
    pub route_s: f64,
    /// A scene that counts was measured for less than it asks, or for over 0.2 s more.
    pub scene_off: bool,
    pub no_panel: bool,
    pub pipelines_made: u64,
    pub varied: bool,
    pub limit: bool,
    pub sync: bool,
    pub again: bool,
    pub focus_back: bool,
    pub usage: Usage,
}

/// Past this many pipelines made in the opening the cache was cold.
pub const COLD: u64 = 1_000;

/// What keeps the result from being compared, and what its reader must know.
pub fn validity(s: &Seen) -> (Vec<&'static str>, Vec<&'static str>) {
    let slack = (s.route_s / 150.0).max(1.0);
    let stops = [
        ("rota_provisoria", s.revision.contains("rc")),
        ("rota_alterada", s.foreign),
        ("cancelado", s.cancelled),
        ("cena_nao_valida", !s.whole),
        ("total_fora_do_tempo", s.scene_off || s.whole && (s.measured_s - s.route_s).abs() > slack),
        ("painel_desligado", s.no_panel),
        ("cache_frio", s.pipelines_made > COLD),
        ("interna_variou", s.varied),
    ];
    let others = s.usage.of("cpu_sistema_pct").zip(s.usage.of("cpu_pct")).is_some_and(|(pc, ours)| pc.0 - ours.0 > 15.0);
    let over = s.usage.of("vram_mb").zip(s.usage.of("vram_orcamento_mb")).is_some_and(|(used, budget)| used.0 > budget.0);
    let notes = [
        ("limite_fps", s.limit),
        ("vsync", s.sync),
        ("outros_programas", others),
        ("vram_acima_do_orcamento", over),
        ("cena_repetida", s.again),
        ("gpu_pct_indisponivel", s.usage.of("gpu_pct").is_none()),
        ("foco_voltou", s.focus_back),
    ];
    let of = |all: &[(&'static str, bool)]| all.iter().filter(|a| a.1).map(|a| a.0).collect();
    (of(&stops), of(&notes))
}

pub fn validity_json((stops, notes): &(Vec<&'static str>, Vec<&'static str>)) -> String {
    let list = |l: &[&str]| l.iter().map(|w| quote(w)).collect::<Vec<_>>().join(",");
    format!("{{\"comparavel\":{},\"impede\":[{}],\"ressalvas\":[{}]}}", stops.is_empty(), list(stops), list(notes))
}

/// A code of [`validity`] in the reader's words.
fn explained(code: &str) -> &'static str {
    match code {
        "rota_provisoria" => said("rota em teste: ainda não vale para comparação online", "route under test: not for online comparison yet"),
        "cancelado" => said("rodada cancelada", "run cancelled"),
        "cena_nao_valida" => said("há cena que não valeu", "some scene does not count"),
        "total_fora_do_tempo" => said("o tempo medido não fechou", "the measured time is off"),
        "painel_desligado" => said("painel desligado", "panel off"),
        "cache_frio" => said("programas da placa compilados nesta abertura: rode de novo", "shaders were compiled in this run: run it again"),
        "interna_variou" => said("a resolução interna mudou no meio", "the internal resolution changed midway"),
        "limite_fps" => said("limite de quadros ligado", "frame limit on"),
        "vsync" => said("VSync ligado", "VSync on"),
        "outros_programas" => said("outros programas usando o processador", "other programs using the processor"),
        "vram_acima_do_orcamento" => said("memória de vídeo acima do disponível", "video memory over its budget"),
        "cena_repetida" => said("cena medida duas vezes", "a scene was measured twice"),
        "gpu_pct_indisponivel" => said("uso da placa não lido", "GPU use not read"),
        "foco_voltou" => said("a janela perdeu o foco", "the window lost focus"),
        _ => said("rota fora do padrão", "not a standard route"),
    }
}

/// The score: ten times the geometric mean of the scenes' real rates (so that no light scene
/// weighs more than a heavy one), or none if one of them does not count.
pub fn score(rates: &[Option<f64>]) -> Option<u64> {
    let logs: Option<Vec<f64>> = rates.iter().map(|r| r.filter(|r| *r > 0.0).map(f64::ln)).collect();
    let logs = logs.filter(|l| !l.is_empty())?;
    Some((10.0 * (logs.iter().sum::<f64>() / logs.len() as f64).exp()).round() as u64)
}

/// The last screen's content.
pub struct Ended<'a> {
    /// The whole route's figures; none if some scene of it does not count.
    pub total: Option<(&'a Stats, &'a Usage)>,
    /// How many scenes count, and how many the route has; the seconds of those that count.
    pub valid: (usize, usize),
    pub valid_s: f64,
    pub route_s: f64,
    pub revision: &'a str,
    pub scenes: Vec<panel::Line>,
    pub facts: &'a Facts,
    pub values: &'a [BenchValue],
    pub validity: &'a (Vec<&'static str>, Vec<&'static str>),
    pub wrote: bool,
}

/// The figures of the whole route, large and small.
fn figures(s: &Stats, usage: &Usage, card_memory: u64) -> [Vec<(String, String)>; 2] {
    let pair = |what: &str, value: String| (what.to_owned(), value);
    let or = |v: Option<String>| v.unwrap_or_else(|| "--".into());
    let gb = |mb: f64| number(mb / 1024.0, 1);
    let mean = |name: &str| usage.of(name).map(|u| u.0);
    // (Of too few frames to be trusted: said so beside the figure.)
    let low = |sure: usize, plain: &'static str, few: &'static str| if s.frames >= sure { plain } else { few };
    let large = vec![
        pair(said("QUADROS POR SEGUNDO", "FRAMES PER SECOND"), number(s.fps_real, 1)),
        pair(said("TEMPO DE QUADRO", "FRAME TIME"), format!("{} ms", number(s.mean_ms, 1))),
        pair(low(SURE_LOW_1, said("1% MAIS LENTO", "1% LOW"), said("1% MAIS LENTO (ESTIMADO)", "1% LOW (ESTIMATE)")), or(s.low_1.map(|l| number(l.fps, 1)))),
        pair(low(SURE_LOW_01, said("0,1% MAIS LENTO", "0.1% LOW"), said("0,1% MAIS LENTO (ESTIMADO)", "0.1% LOW (ESTIMATE)")), or(s.low_01.map(|l| number(l.fps, 1)))),
    ];
    let generated = if s.generated > 0 { format!("{} fps", number(s.fps_shown, 1)) } else { "--".into() };
    let small = vec![
        pair(said("MEDIANA", "MEDIAN"), format!("{} ms", number(s.median_ms, 1))),
        pair("P99", or(s.p99_ms.map(|p| format!("{} ms", number(p, 1))))),
        pair(said("ENGASGOS", "HITCHES"), s.hitch_count.to_string()),
        pair(said("COM QUADROS GERADOS", "WITH GENERATED"), generated),
        pair(said("TEMPERATURA DA PLACA", "GPU TEMPERATURE"), or(mean("gpu_temp_c").map(|t| format!("{t:.0} °C")))),
        pair(said("PROCESSADOR", "CPU"), or(mean("cpu_pct").map(|p| format!("{p:.0}%")))),
        pair(said("PLACA DE VÍDEO", "GPU"), or(mean("gpu_pct").map(|p| format!("{p:.0}%")))),
        pair(said("MEMÓRIA RAM", "RAM"), or(mean("ram_mb").map(|m| format!("{} GB", gb(m))))),
        pair(
            said("MEMÓRIA DE VÍDEO", "VIDEO MEMORY"),
            or(mean("vram_mb").map(|m| format!("{} / {} GB", gb(m), panel::gigabytes(card_memory)))),
        ),
        pair(said("MEMÓRIA EM USO NO PC", "PC MEMORY IN USE"), or(mean("ram_sistema_mb").map(|m| format!("{} GB", gb(m))))),
    ];
    [large, small]
}

/// `s` seconds as minutes and seconds (minutes alone when they are whole).
fn length(s: f64) -> String {
    let s = s.round() as u64;
    if s % 60 == 0 { format!("{} min", s / 60) } else { format!("{} min {} s", s / 60, s % 60) }
}

pub fn last_screen(e: &Ended) -> panel::Final {
    let whole = e.total.is_some();
    let of = said("de", "of");
    let [large, small] = match e.total {
        Some((stats, usage)) => figures(stats, usage, e.facts.card_memory),
        None => [
            vec![
                (said("CENAS QUE VALERAM", "SCENES THAT COUNT").into(), format!("{} {of} {}", e.valid.0, e.valid.1)),
                (said("TEMPO VÁLIDO", "VALID TIME").into(), format!("{} {of} {}", length(e.valid_s), length(e.route_s))),
            ],
            Vec::new(),
        ],
    };
    let f = e.facts;
    let upscaler = match f.upscaler {
        "game" => said("sem upscaler externo", "no external upscaler").to_owned(),
        u => format!("{} {}", u.to_uppercase(), text_of(e.values, "upscaler_mode").map_or("", |m| if m == "default" { "performance" } else { m })),
    };
    let inside = f.render.map_or(String::new(), |(w, h)| format!(" ({w} x {h})"));
    let rays = if f.rays == "on" { said("Ray Tracing ligado", "Ray Tracing on") } else { said("Ray Tracing desligado", "Ray Tracing off") };
    let mut picture = format!("{} x {}  ·  {upscaler}{inside}  ·  {rays}", f.output.0, f.output.1);
    if let Some(g) = f.generator {
        picture += &format!("  ·  {} {}", said("geração de quadros", "frame generation"), g.to_uppercase());
    }
    let mut notes = vec![picture];
    let ram = super::meters::memory_mb().map(|m| format!("{:.0} GB", m as f64 / 1024.0));
    notes.push([Some(f.card.clone()).filter(|c| !c.is_empty()), super::meters::processor(), ram].into_iter().flatten().collect::<Vec<_>>().join("  ·  "));
    let mut warn: Vec<&str> = e.validity.0.iter().chain(&e.validity.1).map(|c| explained(c)).collect();
    warn.truncate(3);
    if !warn.is_empty() {
        notes.push(format!("{} {}.", said("Atenção:", "Please note:"), warn.join("; ")));
    }
    let points = score(&e.scenes.iter().map(|s| s.fps).collect::<Vec<_>>()).filter(|_| whole).map_or(String::new(), |n| format!("  ·  {n} {}", said("pontos", "points")));
    let measured = if whole { format!("{} {}  ·  ", length(e.route_s), said("medidos", "measured")) } else { String::new() };
    panel::Final {
        whole,
        title: if whole {
            said("Benchmark concluído", "Benchmark finished").into()
        } else {
            said("Resultado parcial: nem todas as cenas valeram", "Partial result: not every scene counts").into()
        },
        about: format!("{measured}{} {}{points}", said("revisão", "revision"), e.revision),
        large,
        small,
        scenes: e.scenes.clone(),
        notes,
        foot: if e.wrote {
            said("Resultado salvo. O jogo fecha em instantes e o lançador mostra tudo.", "Result saved. The game closes in a moment and the launcher shows everything.")
        } else {
            said("O resultado não pôde ser salvo: anote os números acima.", "The result could not be saved: write down the figures above.")
        }
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::meters::Reading;
    use super::*;
    use larp_gpu::achievements::json::{Value, parse};

    fn values() -> Vec<BenchValue> {
        let v = |key, text: &str, title: Option<&str>| BenchValue { key, text: text.into(), title: title.map(str::to_owned) };
        vec![
            v("frame_generation", "2x", None),
            v("frame_rate", "default", Some("60")),
            v("reflex", "default", None),
            v("shadow_quality", "high", None),
            v("taa", "default", Some("1")),
            v("upscaler_mode", "balanced", None),
        ]
    }

    #[test]
    fn the_settings_are_in_their_group_with_a_fingerprint_anyone_can_make() {
        let v = parse(&settings_json(&values())).expect("JSON");
        let picture = v.get("imagem").unwrap();
        assert_eq!(picture.get("shadow_quality").and_then(Value::as_str), Some("high"));
        assert!(picture.get("frame_rate").is_none() && v.get("tempo").unwrap().get("frame_rate").is_some());
        let text = "shadow_quality=high\ntaa=default\nupscaler_mode=balanced";
        assert_eq!(v.get("imagem_sha").and_then(Value::as_str), Some(&super::super::sha::hex(text.as_bytes())[..16]));
        assert_eq!(v.get("do_jogo").and_then(|t| t.get("taa")).and_then(Value::as_str), Some("1"));
        // Another value, another fingerprint; another order, the same.
        assert_ne!(fingerprint(&[("a", "1")]), fingerprint(&[("a", "2")]));
        assert_eq!(fingerprint(&[("b", "1"), ("a", "2")]), fingerprint(&[("a", "2"), ("b", "1")]));
    }

    #[test]
    fn the_frame_limit_is_the_one_that_ran() {
        let of = |text: &str, title: Option<&str>| limit_fps(&[BenchValue { key: "frame_rate", text: text.into(), title: title.map(str::to_owned) }]);
        assert_eq!(of("60", None), Some(60.0));
        assert_eq!(of("unlimited", None), None);
        assert_eq!(of("144", None), None, "the most the title offers is no limit");
        assert_eq!(of("default", Some("30")), Some(30.0));
        assert_eq!(of("default", None), None);
        assert_eq!(limit_fps(&[]), None);
    }

    #[test]
    fn the_picture_is_said_whole() {
        let f = Facts { output: (3840, 2160), render: Some((2227, 1253)), rays: "on", upscaler: "dlss", generator: Some("dlss"), ..Facts::default() };
        let v = parse(&picture_json(&f, &values(), false, Some(2.0), Some(120))).expect("JSON");
        assert_eq!(v.get("upscaler_modo").and_then(Value::as_str), Some("balanced"));
        assert_eq!(v.get("limite_fps").and_then(Value::as_f64), Some(60.0));
        assert_eq!(v.get("geracao").and_then(|g| g.get("pedida")).and_then(Value::as_str), Some("2x"));
        assert!(matches!(v.get("interna"), Some(Value::Arr(a)) if a.len() == 2));
        // Nothing known: null, never a made-up figure.
        let v = parse(&picture_json(&Facts { upscaler: "game", rays: "off", ..Facts::default() }, &[], false, None, None)).expect("JSON");
        for key in ["saida", "interna", "hz", "upscaler_modo", "geracao", "limite_fps"] {
            assert!(matches!(v.get(key), Some(Value::Null)), "{key}");
        }
    }

    fn good() -> Seen {
        let mut usage = Usage::default();
        usage.add(&Reading { card_pct: Some(97.0), cpu_pct: Some(40.0), cpu_system_pct: Some(45.0), vram_mb: Some(10_000.0), vram_budget_mb: Some(11_000.0), ..Reading::default() });
        Seen { revision: "2".into(), whole: true, measured_s: 120.4, route_s: 120.0, usage, ..Seen::default() }
    }

    #[test]
    fn only_a_whole_clean_run_of_a_final_route_is_compared() {
        assert_eq!(validity(&good()), (vec![], vec![]));
        let stops = |s: Seen| validity(&s).0;
        assert_eq!(stops(Seen { revision: "2-rc1".into(), ..good() }), ["rota_provisoria"]);
        assert_eq!(stops(Seen { foreign: true, ..good() }), ["rota_alterada"]);
        assert_eq!(stops(Seen { whole: false, cancelled: true, measured_s: 40.0, ..good() }), ["cancelado", "cena_nao_valida"]);
        assert_eq!(stops(Seen { measured_s: 121.1, ..good() }), ["total_fora_do_tempo"]);
        assert_eq!(stops(Seen { measured_s: 603.9, route_s: 600.0, ..good() }), [""; 0]);
        assert_eq!(stops(Seen { measured_s: 604.1, route_s: 600.0, ..good() }), ["total_fora_do_tempo"]);
        assert_eq!(stops(Seen { scene_off: true, ..good() }), ["total_fora_do_tempo"], "the sum fits, a scene does not");
        assert_eq!(stops(Seen { no_panel: true, pipelines_made: COLD + 1, varied: true, ..good() }), ["painel_desligado", "cache_frio", "interna_variou"]);
        assert_eq!(stops(Seen { pipelines_made: COLD, ..good() }), [""; 0]);
        let v = parse(&validity_json(&validity(&good()))).expect("JSON");
        assert_eq!(v.get("comparavel").and_then(Value::as_bool), Some(true));
    }

    #[test]
    fn the_score_is_of_every_scene_alike() {
        assert_eq!(score(&[Some(28.4)]), Some(284));
        assert_eq!(score(&[Some(20.0), Some(80.0)]), Some(400));
        assert_eq!(score(&[Some(20.0), None]), None, "one scene that does not count: no score");
        assert_eq!(score(&[]), None);
        assert_eq!(score(&[Some(0.0)]), None);
    }

    #[test]
    fn a_partial_run_shows_no_figure_of_the_whole() {
        let frames = vec![larp_gpu::bench::Frame { t_us: 0, interval_us: 33_333, generated: 1, pipelines: 0, flags: 0, draws: 0, ..Default::default() }; 3600];
        let stats = super::super::stats::compute(&frames, 120.0, None, None, 1.05);
        let usage = good().usage;
        let facts = Facts { upscaler: "dlss", rays: "on", ..Facts::default() };
        let line = |fps| panel::Line { name: "x".into(), fps, low: None };
        let shown = |total, valid: (usize, usize), scenes| {
            last_screen(&Ended { total, valid, valid_s: valid.0 as f64 * 20.0, route_s: 120.0, revision: "2", scenes, facts: &facts, values: &[], validity: &(vec![], vec![]), wrote: true })
        };
        let all = shown(Some((&stats, &usage)), (6, 6), vec![line(Some(30.0)); 6]);
        assert!(all.whole && all.about.contains("300") && all.about.starts_with("2 min"), "{}", all.about);
        assert_eq!(all.large.len(), 4);
        // The real rate, never the generated frames'; a short sample is said to be one.
        assert!(all.large[0].1.starts_with("30") && !all.large[2].0.contains('(') && all.large[3].0.contains('('), "{:?}", all.large);
        // One does not count, or the run ended before the last: how many, and no rate of them all.
        for scenes in [vec![line(Some(30.0)), line(None)], vec![line(Some(30.0))]] {
            let part = shown(None, (1, 6), scenes);
            assert!(!part.whole && part.small.is_empty() && part.large.len() == 2 && !part.about.contains("300"), "{part:?}");
            assert!(part.large[0].1.starts_with('1') && part.large[0].1.ends_with('6'));
        }
        assert_eq!((length(120.0), length(80.0)), ("2 min".into(), "1 min 20 s".into()));
    }

    #[test]
    fn what_the_reader_must_know_does_not_stop_it() {
        let mut s = Seen { limit: true, sync: true, again: true, focus_back: true, ..good() };
        s.usage.add(&Reading { cpu_pct: Some(40.0), cpu_system_pct: Some(90.0), vram_mb: Some(13_000.0), vram_budget_mb: Some(11_000.0), ..Reading::default() });
        let (stops, notes) = validity(&s);
        assert!(stops.is_empty());
        assert_eq!(notes, ["limite_fps", "vsync", "outros_programas", "vram_acima_do_orcamento", "cena_repetida", "foco_voltou"]);
        assert_eq!(validity(&Seen { usage: Usage::default(), ..good() }).1, ["gpu_pct_indisponivel"]);
    }
}
