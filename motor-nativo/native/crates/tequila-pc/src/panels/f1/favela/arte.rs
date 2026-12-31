//! The menu's letters and pictures: the files of `menu-arte`, which the launcher's package has (`LARP_MENU_ART`, else beside the program or in
//! one of the two folders over it). Without them the menu is there all the same, in Windows' own letters and without pictures.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// A picture, straight-alpha BGRA.
pub(super) struct Figura {
    pub(super) tamanho: (u32, u32),
    pub(super) texels: Vec<u8>,
}

pub(super) const LOGO: &str = "logo-menu";

/// Whose an option is, drawn beside its name: these are in the program itself (`marcas/LEIA.md`).
pub(super) const MARCAS: [&str; 6] = ["marca-nvidia", "marca-amd", "marca-intel", "marca-xbox", "marca-ps", "marca-pc"];
static DAS_MARCAS: &[u8; 6 * 64 * 64] = include_bytes!("marcas/marcas.a8");

pub(super) fn pasta() -> Option<&'static Path> {
    static PASTA: OnceLock<Option<PathBuf>> = OnceLock::new();
    PASTA
        .get_or_init(|| {
            let dita = std::env::var_os("LARP_MENU_ART").filter(|v| !v.is_empty()).map(PathBuf::from);
            let exe = std::env::current_exe().ok();
            let ao_lado = exe.iter().flat_map(|e| e.ancestors().skip(1).take(3)).map(|p| p.join("menu-arte"));
            let achada = dita.into_iter().chain(ao_lado).find(|p| p.is_dir());
            match &achada {
                Some(p) => tracing::info!("menu: its pictures are in {}", p.display()),
                None => tracing::info!("menu: there is no menu-arte folder, so it has no pictures"),
            }
            achada
        })
        .as_deref()
}

/// The menu's letters, for this process only.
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
        let tomou = unsafe { AddFontResourceExW(nome.as_ptr(), SO_NOSSA, std::ptr::null_mut()) } != 0;
        if !tomou {
            tracing::info!("menu: Windows does not take its letters, so it has Windows' own");
        }
        tomou
    })
}

fn le(nome: &str, px: u32) -> Option<Figura> {
    if let Some(n) = MARCAS.iter().position(|m| *m == nome) {
        let cobre = &DAS_MARCAS[n * 64 * 64..][..64 * 64];
        return Some(Figura { tamanho: (64, 64), texels: cobre.iter().flat_map(|a| [0xFF, 0xFF, 0xFF, *a]).collect() });
    }
    let pasta = pasta()?;
    let tamanhos = if px <= 32 { ["-32", "-64", ""] } else { ["-64", "-32", ""] };
    let lugares = [pasta.to_path_buf(), pasta.join("botoes"), pasta.join("selos"), pasta.join("teclas")];
    let arquivo = tamanhos.iter().flat_map(|t| lugares.iter().map(move |l| l.join(format!("{nome}{t}.png")))).find(|p| p.is_file())?;
    do_arquivo(&arquivo)
}

fn do_arquivo(arquivo: &Path) -> Option<Figura> {
    let (w, h, texels) = crate::achievements::picture_file(arquivo)?;
    (w > 0 && h > 0 && texels.len() >= w as usize * h as usize * 4).then_some(Figura { tamanho: (w, h), texels })
}

/// The picture of the box itself, with its thin edge and its shadow; not kept, for the ground made of it is ([`super::pintura`]).
pub(super) fn painel() -> Option<Figura> {
    do_arquivo(&pasta()?.join("painel-9slice.png")).filter(|f| f.tamanho.0 > 192 && f.tamanho.1 > 192)
}

/// The picture of that name for `px` pixels a side, if there is one: read once.
pub(super) fn figura(nome: &str, px: u32) -> Option<Arc<Figura>> {
    type Lidas = HashMap<(String, bool), Option<Arc<Figura>>>;
    static LIDAS: Mutex<Option<Lidas>> = Mutex::new(None);
    let chave = (nome.to_owned(), px <= 32);
    if let Some(ja) = LIDAS.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().get(&chave) {
        return ja.clone();
    }
    let lida = le(nome, px).map(Arc::new);
    LIDAS.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(chave, lida.clone());
    lida
}

/// Reads all of it, so that the first opening waits for no disk.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn prepara() {
    letras();
    super::fotos::prepara();
    figura(LOGO, 64);
    let abas = super::abas::GRUPOS.iter().flat_map(|(_, abas)| *abas).map(|aba| super::abas::icone(aba));
    let botoes = super::pintura::BOTOES.iter().flat_map(|(_, xbox, ps, _)| xbox.iter().chain(*ps).copied());
    for nome in abas.chain(botoes).chain([super::pintura::TAMPA]).chain(super::pintura::ENFEITES.iter().copied()).chain(MARCAS) {
        figura(nome, 32);
        figura(nome, 64);
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn the_marks_are_in_the_program_itself() {
        for marca in MARCAS {
            let f = figura(marca, 16).unwrap();
            assert_eq!((f.tamanho, f.texels.len()), ((64, 64), 64 * 64 * 4));
            assert!(f.texels.chunks_exact(4).any(|t| t[3] == 0xFF) && f.texels.chunks_exact(4).any(|t| t[3] == 0), "{marca}");
        }
        assert!(figura("no-such-picture", 32).is_none());
    }
}
