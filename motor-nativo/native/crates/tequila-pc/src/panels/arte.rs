//! The FAVELA's letters and pictures for what lies over the game outside the menu of F10: the files of `menu-arte`, which the launcher's package has
//! (`LARP_MENU_ART`, else beside the program or in one of the two folders over it). Without them everything is there all the same, in Windows' own
//! letters and with keys written in boxes. (As the menu's own reader of them, `f1/favela/arte.rs`, which is the menu's alone.)
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::lock;

/// The letters: the kit's, and Windows' own where those are not there.
const DO_KIT: &str = "Manrope";
/// The same, a little heavier: the weight the whole menu is written in.
const DO_KIT_MEIO: &str = "Manrope Medium";
const DO_WINDOWS: &str = "Segoe UI";
/// The kit has none of these.
const DO_ORIENTE: &str = "Microsoft YaHei UI";

/// A square picture as large as it is drawn: blue in the lowest byte, its colours multiplied by how much it covers.
pub(super) type Figura = Vec<u32>;

fn pasta() -> Option<&'static Path> {
    static PASTA: OnceLock<Option<PathBuf>> = OnceLock::new();
    PASTA
        .get_or_init(|| {
            let dita = std::env::var_os("LARP_MENU_ART").filter(|v| !v.is_empty()).map(PathBuf::from);
            let exe = std::env::current_exe().ok();
            let ao_lado = exe.iter().flat_map(|e| e.ancestors().skip(1).take(3)).map(|p| p.join("menu-arte"));
            dita.into_iter().chain(ao_lado).find(|p| p.is_dir())
        })
        .as_deref()
}

/// Gives this process the kit's letters. Whether it has them.
pub(super) fn letras() -> bool {
    static UMA: OnceLock<bool> = OnceLock::new();
    *UMA.get_or_init(|| {
        use std::os::windows::ffi::OsStrExt;
        const SO_NOSSA: u32 = 0x10;
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn AddFontResourceExW(name: *const u16, fl: u32, res: *mut std::ffi::c_void) -> i32;
        }
        let Some(arquivo) = pasta().map(|p| p.join("Manrope-Variable.ttf")).filter(|f| f.is_file()) else { return false };
        let nome: Vec<u16> = arquivo.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated path that outlives the call.
        unsafe { AddFontResourceExW(nome.as_ptr(), SO_NOSSA, std::ptr::null_mut()) != 0 }
    })
}

/// Which letters `texto` is written in.
pub(crate) fn letra_de(texto: &str, forte: bool) -> &'static str {
    if texto.chars().any(|c| ('\u{2e80}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{ffef}').contains(&c)) {
        DO_ORIENTE
    } else if letras() {
        if forte { DO_KIT } else { DO_KIT_MEIO }
    } else {
        DO_WINDOWS
    }
}

/// The file's picture: its side and its texels, as [`Figura`] has them.
fn le(nome: &str, px: u32) -> Option<(usize, Figura)> {
    let pasta = pasta()?;
    let tamanhos = if px <= 32 { ["-32", "-64", ""] } else { ["-64", "-32", ""] };
    let lugares = [pasta.to_path_buf(), pasta.join("botoes"), pasta.join("selos")];
    let arquivo = tamanhos.iter().flat_map(|t| lugares.iter().map(move |l| l.join(format!("{nome}{t}.png")))).find(|p| p.is_file())?;
    let (w, h, bgra) = crate::achievements::picture_file(&arquivo)?;
    let (w, h) = (w as usize, h as usize);
    // (In the middle of a square.)
    let lado = w.max(h);
    let mut quadrado = vec![0; lado * lado];
    let (x0, y0) = ((lado - w) / 2, (lado - h) / 2);
    for (i, t) in bgra.chunks_exact(4).take(w * h).enumerate() {
        let a = u32::from(t[3]);
        let de = |c: u8| (u32::from(c) * a + 127) / 255;
        quadrado[(y0 + i / w) * lado + x0 + i % w] = a << 24 | de(t[2]) << 16 | de(t[1]) << 8 | de(t[0]);
    }
    Some((lado, quadrado))
}

/// `de`, a square of `lado`, as a square of `px`.
fn na_medida(de: &[u32], lado: usize, px: usize) -> Figura {
    /// So many places are looked at across a texel, and as many down.
    const VEZES: usize = 4;
    let canal = |t: u32, c: usize| (t >> (8 * c) & 255) as f32;
    // (How far into the picture a place is, the texel before it and the one after.)
    let onde = |i: usize| {
        let v = ((i as f32 + 0.5) / (px * VEZES) as f32 * lado as f32 - 0.5).clamp(0.0, (lado - 1) as f32);
        (v as usize, (v as usize + 1).min(lado - 1), v.fract())
    };
    let mut para = Vec::with_capacity(px * px);
    for y in 0..px {
        for x in 0..px {
            let mut soma = [0.0f32; 4];
            for (y0, y1, fy) in (0..VEZES).map(|n| onde(y * VEZES + n)) {
                for (x0, x1, fx) in (0..VEZES).map(|n| onde(x * VEZES + n)) {
                    let quatro = [(y0, x0, (1.0 - fy) * (1.0 - fx)), (y0, x1, (1.0 - fy) * fx), (y1, x0, fy * (1.0 - fx)), (y1, x1, fy * fx)];
                    for (y, x, parte) in quatro {
                        for (c, s) in soma.iter_mut().enumerate() {
                            *s += canal(de[y * lado + x], c) * parte;
                        }
                    }
                }
            }
            let todos = (VEZES * VEZES) as f32;
            para.push((0..4).fold(0, |t, c| t | ((soma[c] / todos).round() as u32).min(255) << (8 * c)));
        }
    }
    para
}

/// The picture `nome` of the kit, `px` texels a side; none: there is no such file. Read and made once.
pub(super) fn figura(nome: &'static str, px: u32) -> Option<Arc<Figura>> {
    type Feitas = HashMap<(&'static str, u32), Option<Arc<Figura>>>;
    static FEITAS: Mutex<Option<Feitas>> = Mutex::new(None);
    if !(1..=512).contains(&px) {
        return None;
    }
    let mut feitas = lock(&FEITAS);
    let feita = feitas.get_or_insert_default().entry((nome, px));
    feita.or_insert_with(|| le(nome, px).map(|(lado, texels)| Arc::new(na_medida(&texels, lado, px as usize)))).clone()
}

/// Whether the kit has it.
pub(super) fn ha(nome: &'static str) -> bool {
    figura(nome, 16).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_colours_in_another_size() {
        let red = vec![0xff80_0000; 64 * 64];
        assert!(na_medida(&red, 64, 20).iter().all(|&t| t == 0xff80_0000));
        assert_eq!(na_medida(&red, 64, 20).len(), 400);
        // Half of it: the left half stays, the right one is empty, larger as well as smaller.
        let half: Vec<u32> = (0..32 * 32).map(|i| if i % 32 < 16 { 0xffff_ffff } else { 0 }).collect();
        for px in [16, 48] {
            let of = na_medida(&half, 32, px);
            assert_eq!((of[0], of[px - 1]), (0xffff_ffff, 0));
        }
    }

    #[test]
    fn letters_the_kit_lacks_come_from_windows() {
        assert_eq!(letra_de("保存", false), DO_ORIENTE);
        assert_eq!(letra_de("Missão ↑↓", true), letra_de("a", true));
        assert!(figura("no-such-picture", 16).is_none() && !ha("no-such-picture") && figura("no-such-picture", 0).is_none());
    }
}
