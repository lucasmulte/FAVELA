use super::sitios::{self, Site};
use super::*;

/// The game's program laid out as it is mapped, `None` without `TEQUILA_TEST_PROGRAM`.
fn programa() -> Vec<u8> {
    let file = std::fs::read(std::env::var("TEQUILA_TEST_PROGRAM").unwrap()).unwrap();
    let info = larp_pe::ImageInfo::parse(&file).unwrap();
    let mut image = vec![0u8; info.size_of_image as usize];
    image[..0x1000].copy_from_slice(&file[..0x1000]);
    for section in &info.sections {
        let (from, len) = (section.file_offset as usize, section.file_size.min(section.virtual_size) as usize);
        let len = len.min(file.len().saturating_sub(from));
        if len > 0 {
            image[section.rva as usize..][..len].copy_from_slice(&file[from..][..len]);
        }
    }
    image
}

/// Every place these mods use is in the program this engine runs, as the tables say.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn every_place_is_the_programs() {
    let image = programa();
    let base = image.as_ptr() as usize;
    let fora: Vec<&Site> = sitios::todos_os_sitios().into_iter().filter(|s| !sitios::there(base, s)).collect();
    assert!(fora.is_empty(), "{fora:?}");
    for native in sitios::todas_as_natives() {
        // SAFETY: the buffer is the image.
        assert_eq!(unsafe { crate::scripthook::stub_hash(base, image.len(), base + native.rva) }, Some(native.hash), "{:#x}", native.rva);
    }
    // One byte changed: that place is not used.
    let mut outra = image;
    let sitio = sitios::VEHICLE_DELETE;
    outra[sitio.rva + 3] ^= 1;
    assert!(!sitios::there(outra.as_ptr() as usize, &sitio) && !sitios::all_there(outra.as_ptr() as usize, &sitios::DE_TIRAR));
}

/// Every mod off is every mod off, and the title is asked to have its own back.
#[test]
fn all_off_leaves_nothing_on() {
    let _so = crate::settings::alone();
    PRONTO.store(true, Ordering::Release);
    PEDIDOS.lock().unwrap().clear();
    CORRIDA.store(true, Ordering::Relaxed);
    TETO.store(0, Ordering::Relaxed);
    DANO.store(3, Ordering::Relaxed);
    TAMANHO.store(2, Ordering::Relaxed);
    SEM_GRAVIDADE.store(true, Ordering::Relaxed);
    assert!(segura());
    desliga_tudo();
    assert!(!segura());
    // (The trainer's tests turn everything off too.)
    let pedidos = std::mem::take(&mut *PEDIDOS.lock().unwrap());
    assert!(!pedidos.is_empty() && pedidos.iter().all(|p| *p == Pedido::Tudo), "{pedidos:?}");
    HA_PEDIDOS.store(false, Ordering::Relaxed);
}

/// Without the title nothing is asked of it: every deed says why it is not done.
#[test]
fn nothing_is_done_without_the_places() {
    let _so = crate::settings::alone();
    let image = vec![0u8; 0x0B00_0000];
    let base = image.as_ptr() as usize;
    let mut t = Turno::default();
    for pedido in [
        Pedido::Vira(1),
        Pedido::Volta,
        Pedido::Gera(1),
        Pedido::Troca(1),
        Pedido::Adiciona(1),
        Pedido::Pula,
        Pedido::Gravidade(true),
        Pedido::Potencia(1),
        Pedido::Ultimo,
        Pedido::Apaga,
        Pedido::Corrida(true),
        Pedido::MenosUma,
        Pedido::Teto(2),
        Pedido::Dano(1),
    ] {
        // SAFETY: no place is where it should be, so nothing is called.
        let dito = unsafe { faz(base, &mut t, pedido, 10) };
        assert!(dito.is_some_and(|d| d != "mods.result.done"), "{pedido:?}: {dito:?}");
    }
    assert!(t.obra.is_none() && t.flutuam.is_empty() && t.corredor.is_none());
    DANO_MUDADO.store(false, Ordering::Relaxed);
}
