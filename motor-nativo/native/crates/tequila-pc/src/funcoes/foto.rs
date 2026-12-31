//! The photo of each save, for the launcher to show beside it, and the game's own photos (its Photo Mode) in the launcher's gallery.
//!
//! A save's photo is 480 wide, at `FAVELA_FOTOS_DIR\<slot>\v<N>.jpg` with a `.json` beside it. If the window shows no picture of the game just then
//! (the flat screen in which the player saves), the last good photo of a save stands in for it at once, and it is taken again every [`AGAIN_EVERY`]
//! for up to [`AGAIN_FOR`]; a newer save's photo ends that.
//!
//! The renderer hands over the window's picture on a thread of its own ([`pictures::want_texels`]); it is made small, packed and written on ours.
//!
//! From the FAVELA engine's `larp-gpu` `photo.rs` (GPL-3.0-or-later).
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::{jpeg, saveinfo};
use crate::render::pictures;

/// No picture in this time: no photo.
const GIVE_UP: Duration = Duration::from_secs(20);
const WIDTH: u32 = 480;
/// How many photos of a slot stay, the newest.
const KEPT: usize = 40;
const AGAIN_EVERY: Duration = Duration::from_secs(2);
const AGAIN_FOR: Duration = Duration::from_secs(10 * 60);
/// A pixel this near the mean colour is of that colour.
const NEAR: i32 = 12;
/// The share (in hundredths) of one colour that makes a picture flat.
const ONE_COLOUR: usize = 97;
/// A brightness that varies less than this is even.
const EVEN: f64 = 6.0;
/// As dark as this is black, and the share of it that makes a picture black.
const DARK: u32 = 16;
const BLACK: usize = 98;
const QUALITY: u32 = 85;
const GALLERY_QUALITY: u32 = 92;

/// Size, and red, green and blue of each pixel.
type Picture = ([u32; 2], Vec<u8>);

struct Asked {
    path: PathBuf,
    meta: Option<String>,
    at: Instant,
}

/// The photo of the save just written is to go to `path`, and `meta` beside it.
pub(crate) fn request(path: PathBuf, meta: Option<String>) {
    static ON: OnceLock<Mutex<Sender<Asked>>> = OnceLock::new();
    let on = ON.get_or_init(|| {
        let (say, says) = channel();
        if let Err(e) = std::thread::Builder::new().name("favela-foto".into()).spawn(move || take(&says, window)) {
            tracing::warn!("photo: no thread for them: {e}");
        }
        Mutex::new(say)
    });
    let _ = on.lock().unwrap_or_else(PoisonError::into_inner).send(Asked { path, meta, at: Instant::now() });
}

/// The window's next picture.
fn window(most: Duration) -> Option<Picture> {
    let (say, says) = channel();
    pictures::want_texels(move |picture| {
        let _ = say.send(picture);
    });
    match says.recv_timeout(most) {
        Ok(Ok(picture)) => Some(picture),
        Ok(Err(why)) => {
            tracing::warn!("photo: {why}");
            None
        }
        Err(_) => None,
    }
}

/// Takes them one by one; `window` gives the picture there is.
fn take(says: &Receiver<Asked>, window: impl Fn(Duration) -> Option<Picture>) {
    let mut last_good: Option<PathBuf> = None;
    let mut next = says.recv().ok();
    while let Some(asked) = next.take() {
        let mut stands = false;
        next = loop {
            // (The newest is the one that counts.)
            if let Some(newer) = says.try_iter().last() {
                break Some(newer);
            }
            let Some((size, texels)) = window(GIVE_UP) else {
                tracing::warn!("photo: no picture came for the save's photo {}", asked.path.display());
                break says.recv().ok();
            };
            let (small, [w, h]) = small(&texels, size);
            drop(texels);
            let jpeg = jpeg::encode(&small, w, h, QUALITY);
            if jpeg.is_empty() {
                break says.recv().ok();
            }
            if !no_picture(&small) {
                if put(&asked.path, &jpeg, asked.meta.clone()) {
                    tracing::info!("photo: of the save, {} bytes, {} ms after it: {}", jpeg.len(), asked.at.elapsed().as_millis(), asked.path.display());
                    last_good = Some(asked.path);
                }
                break says.recv().ok();
            }
            if !stands {
                stands = true;
                stand_in(&asked, &jpeg, last_good.as_deref());
            }
            if asked.at.elapsed() >= AGAIN_FOR {
                tracing::info!("photo: no picture of the game came for {}: what stands in for it stays", asked.path.display());
                break says.recv().ok();
            }
            match says.recv_timeout(AGAIN_EVERY) {
                Ok(newer) => break Some(newer),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break None,
            }
        };
    }
}

/// Until there is a picture of the game: the last good photo of a save, said to be from before, else the flat one as it is.
fn stand_in(asked: &Asked, flat: &[u8], last_good: Option<&Path>) {
    let before = last_good.filter(|old| *old != asked.path).and_then(|old| std::fs::read(old).ok());
    let done = match &before {
        Some(old) => put(&asked.path, old, Some(from_before(asked.meta.as_deref().unwrap_or("{}")))),
        None => put(&asked.path, flat, asked.meta.clone()),
    };
    if done {
        tracing::info!("photo: the window shows no picture of the game: {} stands in for {}", if before.is_some() { "the last good one" } else { "what it shows" }, asked.path.display());
    }
}

/// `meta` (one JSON object) that says the photo is from before the save, too.
fn from_before(meta: &str) -> String {
    match meta.trim_end().strip_suffix('}').map(str::trim_end) {
        Some(head) if head.ends_with('{') => format!("{head}\"de_antes\":true}}"),
        Some(head) if head.trim_start().starts_with('{') => format!("{head}, \"de_antes\":true}}"),
        _ => "{\"de_antes\":true}".to_owned(),
    }
}

/// Made [`WIDTH`] wide, each pixel the mean of a few of those it stands for.
fn small(texels: &[u8], [width, height]: [u32; 2]) -> (Vec<u8>, [u32; 2]) {
    let w = WIDTH.min(width);
    if w == 0 || height == 0 || texels.len() < 3 * width as usize * height as usize {
        return (Vec::new(), [0; 2]);
    }
    let h = ((u64::from(w) * u64::from(height) / u64::from(width)) as u32).max(1);
    let mut out = Vec::with_capacity(3 * w as usize * h as usize);
    let part = |n: usize, of: usize, from: usize| (n * from / of, ((n + 1) * from / of).max(n * from / of + 1).min(from));
    let [w_, h_, width, height] = [w, h, width, height].map(|n| n as usize);
    for oy in 0..h_ {
        let (y0, y1) = part(oy, h_, height);
        for ox in 0..w_ {
            let (x0, x1) = part(ox, w_, width);
            let (nx, ny) = ((x1 - x0).min(4), (y1 - y0).min(4));
            let mut sum = [0u32; 3];
            for j in 0..ny {
                let y = y0 + (y1 - y0) * (2 * j + 1) / (2 * ny);
                for i in 0..nx {
                    let x = x0 + (x1 - x0) * (2 * i + 1) / (2 * nx);
                    let at = 3 * (y * width + x);
                    for (s, &c) in sum.iter_mut().zip(&texels[at..at + 3]) {
                        *s += u32::from(c);
                    }
                }
            }
            let n = (nx * ny) as u32;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    (out, [w, h])
}

/// Nearly all of one colour, evenly bright, or black: a menu's screen, not the game.
fn no_picture(rgb: &[u8]) -> bool {
    let n = rgb.len() / 3;
    if n == 0 {
        return false;
    }
    let (mut sum, mut lit, mut squares, mut dark) = ([0u64; 3], 0u64, 0u64, 0usize);
    for p in rgb.chunks_exact(3) {
        for (s, &c) in sum.iter_mut().zip(p) {
            *s += u64::from(c);
        }
        let y = (77 * u32::from(p[0]) + 150 * u32::from(p[1]) + 29 * u32::from(p[2])) >> 8;
        lit += u64::from(y);
        squares += u64::from(y * y);
        dark += usize::from(y <= DARK);
    }
    let mean = sum.map(|s| ((s + n as u64 / 2) / n as u64) as i32);
    let near = rgb.chunks_exact(3).filter(|p| p.iter().zip(mean).all(|(&c, m)| (i32::from(c) - m).abs() <= NEAR)).count();
    let level = lit as f64 / n as f64;
    let deviation = (squares as f64 / n as f64 - level * level).max(0.0).sqrt();
    near * 100 >= n * ONE_COLOUR || deviation < EVEN || dark * 100 >= n * BLACK
}

/// Writes the photo and then `json` beside it, each whole or not there, and lets the oldest of a slot go.
fn put(path: &Path, jpeg: &[u8], json: Option<String>) -> bool {
    let whole = |path: &Path, extension: &str, bytes: &[u8]| {
        let new = path.with_extension(extension);
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        std::fs::write(&new, bytes)?;
        std::fs::rename(&new, path)
    };
    if let Err(e) = whole(path, "jpg.new", jpeg) {
        tracing::warn!("photo: {}: {e}", path.display());
        return false;
    }
    if let Some(json) = json
        && let Err(e) = whole(&path.with_extension("json"), "json.new", json.as_bytes())
    {
        tracing::warn!("photo: what goes beside {}: {e}", path.display());
    }
    prune(path.parent().unwrap_or(Path::new(".")));
    true
}

/// The number of `v<N>.jpg`; none for a photo of the gallery.
fn number_of(name: &str) -> Option<u64> {
    name.strip_prefix('v')?.strip_suffix(".jpg")?.parse().ok()
}

fn prune(folder: &Path) {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut photos: Vec<(u64, PathBuf)> = all.filter_map(|e| Some((number_of(&e.file_name().to_string_lossy())?, e.path()))).collect();
    photos.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in photos.into_iter().skip(KEPT) {
        let _ = std::fs::remove_file(old.with_extension("json"));
        let _ = std::fs::remove_file(old);
    }
}

// ---- The gallery ---------------------------------------------------------------------------------------------------------------------------

/// The player took a photo in the game: the whole picture goes to the launcher's gallery too. From the game's thread; it does not wait.
pub(crate) fn galeria() {
    let taken = || {
        let Some(folder) = saveinfo::gallery_dir() else { return };
        let at = saveinfo::unix_now();
        let Some(([w, h], texels)) = window(GIVE_UP) else {
            return tracing::warn!("photo: no picture came for the gallery");
        };
        let path = free_name(&folder, &saveinfo::point_name(at), Path::exists);
        if put(&path, &jpeg::encode(&texels, w, h, GALLERY_QUALITY), Some(gallery_line(at, w, h))) {
            tracing::info!("photo: in the gallery: {}", path.display());
        }
    };
    if let Err(e) = std::thread::Builder::new().name("favela-galeria".into()).spawn(taken) {
        tracing::warn!("photo: {e}");
    }
}

fn free_name(folder: &Path, stamp: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let more = (2u32..).map(|n| folder.join(format!("foto-{stamp}-{n}.jpg")));
    std::iter::once(folder.join(format!("foto-{stamp}.jpg"))).chain(more).find(|p| !taken(p)).expect("a free name")
}

fn gallery_line(t: i64, width: u32, height: u32) -> String {
    format!("{{\"versao\":1,\"t\":{t},\"largura\":{width},\"altura\":{height},\"origem\":\"jogo\"}}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A picture with something in it.
    fn game([w, h]: [u32; 2]) -> Picture {
        ([w, h], (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w % 199) as u8, (i * 7 % 256) as u8]).collect())
    }

    fn flat(size: [u32; 2]) -> Picture {
        (size, [200, 180, 20].repeat((size[0] * size[1]) as usize))
    }

    fn folder(what: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("favela-foto-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_menus_screen_is_no_picture_of_the_game() {
        assert!(no_picture(&flat([64, 36]).1) && no_picture(&[3; 3 * 400]) && !no_picture(&game([64, 36]).1));
    }

    #[test]
    fn a_photo_keeps_the_pictures_shape() {
        let (rgb, size) = small(&game([3840, 2160]).1, [3840, 2160]);
        assert_eq!((size, rgb.len()), ([480, 270], 3 * 480 * 270));
        assert_eq!(small(&game([320, 200]).1, [320, 200]).1, [320, 200]);
        assert_eq!(small(&[], [10, 10]).1, [0, 0]);
    }

    #[test]
    fn a_save_gets_its_photo_and_one_from_before_stands_in_for_a_flat_one() {
        let folder = folder("espera");
        let [first, second] = ["SARC0001/v7.jpg", "SARC0002/v3.jpg"].map(|name| folder.join(name));
        let ask = |path: &Path| Asked { path: path.to_owned(), meta: Some("{\"unix\": 5}".into()), at: Instant::now() };
        let beside = |path: &Path| std::fs::read_to_string(path.with_extension("json")).unwrap();
        let (say, says) = channel();
        say.send(ask(&first)).unwrap();
        // The first save has a good picture; the second one a flat one, and then a good one.
        let (say, calls) = (RefCell::new(Some(say)), RefCell::new(0));
        take(&says, |_| {
            *calls.borrow_mut() += 1;
            match *calls.borrow() {
                1 => {
                    let say = say.borrow().as_ref().unwrap().clone();
                    let second = ask(&second);
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(500));
                        let _ = say.send(second);
                    });
                    Some(game([960, 540]))
                }
                2 => Some(flat([960, 540])),
                _ => {
                    assert_eq!(beside(&second), "{\"unix\": 5, \"de_antes\":true}");
                    assert_eq!(std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap());
                    say.borrow_mut().take();
                    Some(game([960, 540]))
                }
            }
        });
        assert_eq!((beside(&first), beside(&second), *calls.borrow()), ("{\"unix\": 5}".to_owned(), "{\"unix\": 5}".to_owned(), 3));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_the_newest_of_a_slot_stay_and_a_gallerys_all_do() {
        let folder = folder("poda");
        std::fs::create_dir_all(&folder).unwrap();
        for n in 1..=KEPT + 3 {
            std::fs::write(folder.join(format!("v{n}.jpg")), "x").unwrap();
            std::fs::write(folder.join(format!("foto-{n}.jpg")), "x").unwrap();
        }
        prune(&folder);
        assert!(!folder.join("v3.jpg").exists() && folder.join("v4.jpg").exists() && folder.join("foto-1.jpg").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn two_photos_of_one_second_have_two_names() {
        let folder = Path::new("g");
        let first = folder.join("foto-20261230-101112.jpg");
        assert_eq!(free_name(folder, "20261230-101112", |_| false), first);
        assert_eq!(free_name(folder, "20261230-101112", |p| p == first), folder.join("foto-20261230-101112-2.jpg"));
        assert_eq!(gallery_line(7, 3840, 2160), r#"{"versao":1,"t":7,"largura":3840,"altura":2160,"origem":"jogo"}"#);
    }
}
