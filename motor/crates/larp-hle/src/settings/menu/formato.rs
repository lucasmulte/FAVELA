//! FAVELA (22/12/2026, the owner's request): the row "Formato da tela" (`screen_shape`) over the
//! resolution's in Tela e FPS, and what the resolution's row says of the monitor.
//!
//! The shape is never kept: it is the resolution's ([`larp_game::settings::Shape::of`]), so a
//! file of before goes on as it was. Choosing one chooses the size of that shape that goes best
//! with the monitor; automatic is the monitor's own shape. Left and right on the resolution go
//! through the sizes of the shape shown; A opens the list of them all, as before.
//!
//! Any shape may be chosen on any monitor: the picture keeps its own and the rest is black bars
//! (`larp_gpu` `planes::aspect_viewport`), which the row says before it is chosen for good.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_core::i18n::{format, text};
use larp_game::settings::{SETTINGS, SHAPE_KEY, Shape, size_of};

use super::*;

const RESOLUTION: &str = "resolution";
/// With no monitor known and nothing chosen: the title's own size.
const TITLES_OWN: (u32, u32) = (3840, 2160);

/// The size in use of the monitor the game is on, in its own pixels (whatever Windows' scale).
/// Asked again at most every two seconds: the window may go to another one.
fn monitor() -> Option<(u32, u32)> {
    static SEEN: Mutex<Option<(Instant, Option<(u32, u32)>)>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, size)) = *seen
        && at.elapsed() < Duration::from_secs(2)
    {
        return size;
    }
    let size = ask_monitor();
    *seen = Some((Instant::now(), size));
    size
}

#[cfg(test)]
fn ask_monitor() -> Option<(u32, u32)> {
    None
}

#[cfg(not(test))]
fn ask_monitor() -> Option<(u32, u32)> {
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: plain queries that fill structures of ours with their sizes in them.
    unsafe {
        let mut m: MONITORINFOEXW = std::mem::zeroed();
        m.monitorInfo.cbSize = size_of_val(&m) as u32;
        if GetMonitorInfoW(MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY), (&raw mut m).cast()) == 0 {
            return None;
        }
        let mut d: DEVMODEW = std::mem::zeroed();
        d.dmSize = size_of_val(&d) as u16;
        if EnumDisplaySettingsW(m.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut d) == 0 {
            return None;
        }
        (d.dmPelsWidth > 0 && d.dmPelsHeight > 0).then_some((d.dmPelsWidth, d.dmPelsHeight))
    }
}

/// The sizes of the resolution's option.
fn sizes() -> &'static [larp_game::settings::Choice] {
    SETTINGS.iter().find(|s| s.key == RESOLUTION).map_or(&[], |s| s.choices)
}

/// The place in [`sizes`] of the size of `shape` that goes best with `monitor`: its own size,
/// else the largest that fits in it, else the smallest there is.
fn best(shape: Shape, monitor: Option<(u32, u32)>) -> Option<usize> {
    let (mw, mh) = monitor.unwrap_or(TITLES_OWN);
    let of: Vec<(usize, (u32, u32))> =
        sizes().iter().enumerate().map(|(i, c)| (i, size_of(c.value))).filter(|&(_, (w, h))| Shape::of(w, h) == Some(shape)).collect();
    let pixels = |&(_, (w, h)): &(usize, (u32, u32))| u64::from(w) * u64::from(h);
    let fits = of.iter().filter(|(_, (w, h))| *w <= mw && *h <= mh).max_by_key(|s| pixels(s));
    fits.or_else(|| of.iter().min_by_key(|s| pixels(s))).map(|s| s.0)
}

fn resolution_at(s: &State) -> Option<usize> {
    s.opts.iter().position(|o| o.def.key == RESOLUTION)
}

/// The size `pick` of the resolution stands for: its choice's, or for the default the title's own.
fn size_at(opt: &super::super::Opt, pick: Pick) -> (u32, u32) {
    let v = opt.env.as_ref().map(|(_, v)| *v).or_else(|| pick.map(|i| opt.def.choices[i].value)).or(opt.title);
    v.map(size_of).filter(|&(w, h)| w > 0 && h > 0).unwrap_or(TITLES_OWN)
}

/// The shape the resolution chosen has now.
pub(super) fn shown(s: &State) -> Option<Shape> {
    let opt = &s.opts[resolution_at(s)?];
    let (w, h) = size_at(opt, opt.wanted);
    Shape::of(w, h)
}

/// Item `at` of the shape's list set (`None`: automatic, the monitor's).
pub(super) fn choose(s: &mut State, to: Pick) {
    let Some(r) = resolution_at(s) else { return };
    if let Some(var) = s.opts[r].def.env.filter(|_| s.opts[r].env.is_some()) {
        s.menu.note = Some(format("menu.note.fixed_by_env", &[&var]));
        return;
    }
    let (now, own) = (shown(s), monitor().and_then(|(w, h)| Shape::of(w, h)));
    let Some(shape) = to.map_or(Some(own.unwrap_or(Shape::Wide16x9)), |i| Shape::ALL.get(i).copied()) else { return };
    let has = s.opts[r].wanted;
    // Automatic takes no size larger than the monitor; one whose shape is none of ours says nothing.
    let good = |s: &State, pick: Pick| {
        let (w, h) = size_at(&s.opts[r], pick);
        to.is_some() || own.is_none() || monitor().is_none_or(|(mw, mh)| w <= mw && h <= mh)
    };
    // The shape there already is keeps its size: a smaller one was chosen on purpose.
    if now == Some(shape) && good(s, has) {
        return;
    }
    let left = s.menu.shape_left.iter().find(|(of, _)| *of == shape).map(|&(_, pick)| pick);
    if let Some(now) = now {
        s.menu.shape_left.retain(|(of, _)| *of != now);
        s.menu.shape_left.push((now, has));
    }
    if let Some(pick) = left.filter(|&pick| now != Some(shape) && good(s, pick)).or_else(|| best(shape, monitor()).map(Some)) {
        change(s, r, pick);
    }
}

/// The step after (`right`) or before the one shown, among the resolution's picks of its shape:
/// the default with those of the shape it has.
fn beside(opt: &super::super::Opt, shape: Option<Shape>, right: bool) -> Pick {
    let shape = shape.unwrap_or(Shape::Wide16x9);
    let of = |p: Pick| {
        let v = p.map(|i| opt.def.choices[i].value).or(opt.title);
        let (w, h) = v.map(size_of).filter(|&(w, h)| w > 0 && h > 0).unwrap_or(TITLES_OWN);
        Shape::of(w, h) == Some(shape)
    };
    let picks: Vec<Pick> = std::iter::once(None).chain((0..opt.def.choices.len()).map(Some)).filter(|&p| of(p)).collect();
    let n = picks.len();
    match picks.iter().position(|&p| p == opt.wanted) {
        Some(at) => picks[(at + if right { 1 } else { n - 1 }) % n],
        None => picks.first().copied().flatten(),
    }
}

/// The actions of the two rows; false: not one of theirs, or an action the menu does itself.
pub(super) fn act(s: &mut State, o: usize, act: u32) -> bool {
    match s.opts[o].def.key {
        SHAPE_KEY => {
            if act & DEFAULT != 0 {
                choose(s, None);
            } else if act & (LEFT | RIGHT) != 0 {
                let n = Shape::ALL.len();
                let at = shown(s).and_then(|now| Shape::ALL.iter().position(|&x| x == now));
                let step = if act & RIGHT != 0 { 1 } else { n - 1 };
                choose(s, Some(at.map_or(0, |at| (at + step) % n)));
            } else if act & CONFIRM != 0 {
                let items = std::iter::once(text("menu.shape.auto").to_owned()).chain(Shape::ALL.into_iter().map(named)).collect();
                let at = shown(s).and_then(|now| Shape::ALL.iter().position(|&x| x == now)).map_or(0, |at| at + 1);
                set_list(s, Some(ValueList::new(ListOf::Setting(o), items, at)));
            } else {
                return false;
            }
            true
        }
        RESOLUTION if act & (LEFT | RIGHT) != 0 && act & DEFAULT == 0 => {
            let to = beside(&s.opts[o], shown(s), act & RIGHT != 0);
            change(s, o, to);
            true
        }
        _ => false,
    }
}

/// A shape's name, the monitor's said to be the one recommended.
fn named(shape: Shape) -> String {
    let own = monitor().and_then(|(w, h)| Shape::of(w, h));
    if own == Some(shape) { format("menu.shape.recommended", &[&shape.name()]) } else { shape.name().to_owned() }
}

/// What the output `(w, h)` is on a monitor of `(mw, mh)`: bars, and a picture made smaller.
fn on_monitor((w, h): (u32, u32), (mw, mh): (u32, u32)) -> String {
    let mut said = Vec::new();
    let (out, own) = (f64::from(w) / f64::from(h), f64::from(mw) / f64::from(mh));
    let monitor = format!("{mw}x{mh}");
    if (out / own - 1.0).abs() > 0.02 {
        said.push(format(if out > own { "menu.shape.bars_top" } else { "menu.shape.bars_sides" }, &[&monitor]));
    }
    if w > mw || h > mh {
        said.push(format("menu.shape.larger", &[&monitor]));
    }
    said.join("  ")
}

/// What these rows say besides what every option's does.
pub(super) fn dress(s: &State, o: usize, line: &mut Line) {
    let key = s.opts[o].def.key;
    if key == SHAPE_KEY {
        line.value = shown(s).map_or_else(|| text("menu.shape.other").to_owned(), named);
        line.status = String::new();
    }
    if (key == SHAPE_KEY || key == RESOLUTION)
        && let Some(mon) = monitor()
        && let Some(r) = resolution_at(s)
    {
        let opt = &s.opts[r];
        let said = on_monitor(size_at(opt, opt.wanted), mon);
        if !said.is_empty() {
            line.status = if line.status.is_empty() { said } else { format!("{}  {said}", line.status) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(name: &str) -> State {
        super::super::super::State {
            path: std::env::temp_dir().join(format!("larp-formato-{name}-{}.ini", std::process::id())),
            file: super::file::File::parse(""),
            opts: SETTINGS.iter().map(|def| super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None }).collect(),
            menu: Default::default(),
            manager: None,
            live: true,
            applied: true,
            unread: false,
        }
    }

    fn chosen(s: &State) -> Option<&'static str> {
        let opt = &s.opts[resolution_at(s).unwrap()];
        opt.wanted.map(|i| opt.def.choices[i].text)
    }

    fn text_of(i: Option<usize>) -> &'static str {
        sizes()[i.unwrap()].text
    }

    #[test]
    fn a_shape_takes_the_size_that_goes_best_with_the_monitor() {
        let on = |shape, m| text_of(best(shape, Some(m)));
        assert_eq!(on(Shape::Ultra21x9, (3440, 1440)), "3440x1440");
        assert_eq!(on(Shape::Ultra21x9, (3840, 2160)), "3840x1600");
        assert_eq!(on(Shape::Ultra21x9, (5120, 2160)), "5120x2160");
        assert_eq!(on(Shape::Ultra32x9, (3840, 2160)), "3840x1080");
        assert_eq!(on(Shape::Ultra32x9, (5120, 1440)), "5120x1440");
        assert_eq!(on(Shape::Four3, (3840, 2160)), "1600x1200");
        assert_eq!(on(Shape::Wide16x9, (3440, 1440)), "2560x1440");
        assert_eq!(on(Shape::Wide16x10, (2880, 1800)), "2880x1800");
        // None fits: the smallest there is.
        assert_eq!(on(Shape::Ultra32x9, (1920, 1080)), "3840x1080");
        assert_eq!(text_of(best(Shape::Wide16x9, None)), "3840x2160");
        for shape in Shape::ALL {
            assert!(best(shape, None).is_some(), "{shape:?}");
        }
    }

    #[test]
    fn a_shape_chosen_is_the_resolutions_and_nothing_else_is_written() {
        let mut s = state("troca");
        assert_eq!(shown(&s), Some(Shape::Wide16x9), "a file of before, with no resolution");
        choose(&mut s, Shape::ALL.iter().position(|&x| x == Shape::Ultra21x9));
        assert_eq!((chosen(&s), shown(&s)), (Some("3840x1600"), Some(Shape::Ultra21x9)));
        let shape = s.opts.iter().position(|o| o.def.key == SHAPE_KEY).unwrap();
        assert_eq!(s.opts[shape].wanted, None);
        let file = std::fs::read_to_string(&s.path).unwrap();
        assert!(file.contains("resolution = 3840x1600") && !file.contains(SHAPE_KEY), "{file}");
        // Automatic, with no monitor to ask: 16:9, as it was left (the default).
        choose(&mut s, None);
        assert_eq!((chosen(&s), shown(&s)), (None, Some(Shape::Wide16x9)));
        let _ = std::fs::remove_file(&s.path);
    }

    #[test]
    fn going_to_another_shape_and_back_brings_the_size_there_was() {
        let mut s = state("volta");
        let r = resolution_at(&s).unwrap();
        let place = |text| sizes().iter().position(|c| c.text == text);
        let shape = s.opts.iter().position(|o| o.def.key == SHAPE_KEY).unwrap();
        for (a, b) in [("1920x1080", "3440x1440"), ("2560x1440", "2560x1080")] {
            s.opts[r].wanted = place(a);
            s.menu.shape_left.clear();
            assert!(act(&mut s, shape, RIGHT) && chosen(&s) != Some(a));
            assert!(act(&mut s, shape, LEFT));
            assert_eq!(chosen(&s), Some(a));
            // Automatic keeps the smaller size chosen on purpose.
            choose(&mut s, None);
            assert_eq!(chosen(&s), Some(a));
            // And the same for a shape that is not 16:9.
            let wide = Shape::ALL.iter().position(|&x| x == Shape::Ultra21x9);
            choose(&mut s, wide);
            s.opts[r].wanted = place(b);
            choose(&mut s, None);
            assert_eq!(chosen(&s), Some(a));
            choose(&mut s, wide);
            assert_eq!(chosen(&s), Some(b));
        }
        let _ = std::fs::remove_file(&s.path);
    }

    #[test]
    fn left_and_right_stay_in_the_shape_and_reach_all_of_it() {
        let mut s = state("setas");
        let r = resolution_at(&s).unwrap();
        for shape in Shape::ALL {
            choose(&mut s, Shape::ALL.iter().position(|&x| x == shape));
            let first = s.opts[r].wanted;
            let mut seen = vec![first];
            loop {
                assert!(act(&mut s, r, RIGHT));
                assert_eq!(shown(&s), Some(shape));
                if s.opts[r].wanted == first {
                    break;
                }
                seen.push(s.opts[r].wanted);
                assert!(seen.len() <= 24, "{shape:?}");
            }
            let all = sizes().iter().filter(|c| { let (w, h) = size_of(c.value); Shape::of(w, h) == Some(shape) }).count();
            assert_eq!(seen.len(), all + usize::from(shape == Shape::Wide16x9), "{shape:?}");
            act(&mut s, r, RIGHT);
            act(&mut s, r, LEFT);
            assert_eq!(s.opts[r].wanted, first, "{shape:?}");
        }
        let _ = std::fs::remove_file(&s.path);
    }

    #[test]
    fn a_resolution_fixed_by_its_variable_is_not_changed_by_the_shape() {
        let mut s = state("variavel");
        let r = resolution_at(&s).unwrap();
        s.opts[r].env = Some(("3440x1440".into(), larp_game::settings::size(3440, 1440)));
        assert_eq!(shown(&s), Some(Shape::Ultra21x9));
        choose(&mut s, Some(0));
        assert!(s.opts[r].wanted.is_none() && s.menu.note.is_some());
    }

    #[test]
    fn bars_and_a_larger_picture_are_said() {
        assert_eq!(on_monitor((3840, 2160), (3840, 2160)), "");
        assert_eq!(on_monitor((2560, 1440), (3840, 2160)), "");
        let said = |key: &str, m: &str| format(key, &[&m]);
        assert_eq!(on_monitor((3840, 1600), (3840, 2160)), said("menu.shape.bars_top", "3840x2160"));
        assert_eq!(on_monitor((1440, 1080), (1920, 1080)), said("menu.shape.bars_sides", "1920x1080"));
        assert_eq!(on_monitor((3840, 2160), (1920, 1080)), said("menu.shape.larger", "1920x1080"));
        assert!(on_monitor((5120, 1440), (3840, 2160)).contains(&said("menu.shape.larger", "3840x2160")));
    }
}
