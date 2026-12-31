//! Nenhum save some (FAVELA): o que um save novo substitui e o que o jogo apaga saem da vista do jogo, não do disco.
//!
//! - A versão que um save novo tirou do lugar vai para `<vaga>\.antigas\v<N>-<aaaammdd-hhmm>`, com a hora do PC em que ela foi salva. Ficam as
//!   [`FICAM`] mais novas. Pasta com outro nome ali, como as `outra-linha-...` do motor de reserva, não é contada nem mexida.
//! - A vaga que o jogo apaga vai inteira para `.apagadas\<vaga>-<aaaammdd-hhmm>`, ao lado das vagas. Ficam as [`FICAM`] mais novas.
//! - O que não dá para mudar de lugar fica onde está, com uma linha no log. Nunca é apagado por não ter dado para mudar.
//!
//! São os mesmos nomes e a mesma regra do motor de reserva (`xgamesave.rs` do Motor FAVELA, GPL-3.0-or-later, de onde veio este código), para os
//! dois lerem a mesma pasta.
use std::io::Result as Io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use larp_core::patience::Patience;

/// Dentro da vaga: as versões que saves mais novos substituíram.
pub(super) const ANTIGAS: &str = ".antigas";
/// Ao lado das vagas: as que o jogo apagou.
pub(super) const APAGADAS: &str = ".apagadas";
/// Quantas ficam em cada uma das duas.
const FICAM: usize = 10;

/// Tira a versão `versao` (`<vaga>\v<N>`) da vista do jogo e guarda em `.antigas`. `manifesto` diz quando ela foi salva.
pub(super) fn guarda(versao: &Path, manifesto: &str, paciencia: &Patience) {
    let (Some(vaga), Some(nome)) = (versao.parent(), versao.file_name()) else { return };
    let nome = nome.to_string_lossy();
    let salva = std::fs::metadata(versao.join(manifesto))
        .or_else(|_| std::fs::metadata(versao))
        .and_then(|m| m.modified())
        .unwrap_or_else(|_| SystemTime::now());
    let antigas = vaga.join(ANTIGAS);
    match muda(versao, &antigas, &format!("{nome}-{}", minuto(salva)), paciencia) {
        Ok(para) => tracing::info!("saves: {}: {nome} foi para {ANTIGAS}/{para}", vaga.display()),
        Err(e) => {
            tracing::warn!("saves: {}: {nome} fica onde está, não deu para guardar: {e}", vaga.display());
            return;
        }
    }
    poda(&antigas, |nome| {
        let (versao, resto) = nome.split_once('-')?;
        Some((hora(resto)?, super::saves::version(versao)?))
    });
}

/// Tira a vaga `vaga` da vista do jogo e guarda em `.apagadas`, com o nome `nome`.
pub(super) fn guarda_vaga(vaga: &Path, nome: &str, paciencia: &Patience) -> Io<()> {
    let raiz = vaga.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    // (Sem isto a pasta `.apagadas` nasceria para guardar uma vaga que não existe.)
    std::fs::symlink_metadata(vaga)?;
    let apagadas = raiz.join(APAGADAS);
    let para = muda(vaga, &apagadas, &format!("{nome}-{}", minuto(SystemTime::now())), paciencia)?;
    tracing::info!("saves: {nome}: apagada pelo jogo, guardada em {APAGADAS}/{para}");
    poda(&apagadas, |nome| {
        // (`<nome>~<16 letras>-<hora>[-<n>]`)
        let (_, resto) = nome.rsplit_once('~')?;
        let (codigo, resto) = resto.split_once('-')?;
        (codigo.len() == 16 && codigo.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
        Some((hora(resto)?, 0))
    });
    Ok(())
}

/// Muda `de` para `pasta\<base>`, ou `<base>-2`, `<base>-3`... quando já há uma do mesmo minuto. Dá o nome que ficou.
fn muda(de: &Path, pasta: &Path, base: &str, paciencia: &Patience) -> Io<String> {
    paciencia.with(|| std::fs::create_dir_all(pasta))?;
    // (Depois do maior número que há, não no primeiro livre: um nome que a poda deixou livre contaria como o mais velho e sairia na hora.)
    let maior = nomes(pasta)
        .iter()
        .filter_map(|nome| match nome.strip_prefix(base)? {
            "" => Some(1),
            mais => mais.strip_prefix('-')?.parse::<u64>().ok(),
        })
        .max();
    let nome = maior.map_or_else(|| base.to_owned(), |n| format!("{base}-{}", n + 1));
    paciencia.with(|| std::fs::rename(de, pasta.join(&nome)))?;
    Ok(nome)
}

/// Deixa em `pasta` só as [`FICAM`] mais novas das que `chave` conhece. As outras não são contadas nem mexidas.
fn poda(pasta: &Path, chave: impl Fn(&str) -> Option<((String, u64), u64)>) {
    let mut todas: Vec<_> = nomes(pasta).into_iter().filter_map(|nome| Some((chave(&nome)?, nome))).collect();
    // (Da mais nova para a mais velha: pela hora, pela versão e pelo número do mesmo minuto.)
    todas.sort_unstable_by(|((a, va), _), ((b, vb), _)| (&b.0, *vb, b.1).cmp(&(&a.0, *va, a.1)));
    for (_, nome) in todas.into_iter().skip(FICAM) {
        match std::fs::remove_dir_all(pasta.join(&nome)) {
            Ok(()) => tracing::info!("saves: {}: {nome} saiu (ficam as {FICAM} mais novas)", pasta.display()),
            Err(e) => tracing::warn!("saves: {}: {nome} não saiu: {e}", pasta.display()),
        }
    }
}

/// `aaaammdd-hhmm` ou `aaaammdd-hhmm-<n>`: a hora e o número (1 quando não há).
fn hora(texto: &str) -> Option<(String, u64)> {
    let hora = texto.get(..13)?;
    if !hora.bytes().enumerate().all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() }) {
        return None;
    }
    let n = match &texto[13..] {
        "" => 1,
        mais => mais.strip_prefix('-')?.parse().ok()?,
    };
    Some((hora.to_owned(), n))
}

fn nomes(pasta: &Path) -> Vec<String> {
    let todas = std::fs::read_dir(pasta).into_iter().flatten().flatten();
    todas.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect()
}

// ---- A hora do PC ------------------------------------------------------------------------------------------------------------------------

/// Uma hora desde 1970 no relógio do PC: ano, mês, dia, hora, minuto e segundo, e quantos minutos ela está à frente da hora universal.
pub(super) fn no_pc(segundos: i64) -> ([i64; 6], i64) {
    let adiante = adiante(segundos);
    (calendario(segundos + adiante * 60), adiante)
}

/// `aaaammdd-hhmm` no relógio do PC.
fn minuto(quando: SystemTime) -> String {
    let segundos = quando.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let [ano, mes, dia, hora, min, _] = no_pc(segundos).0;
    format!("{ano:04}{mes:02}{dia:02}-{hora:02}{min:02}")
}

fn adiante(segundos: i64) -> i64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    const DE_1601: u64 = 116_444_736_000_000_000;
    let partes = |t: u64| FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let aqui = DE_1601 + segundos.max(0) as u64 * 10_000_000;
    let mut la = partes(0);
    // SAFETY: duas estruturas nossas.
    if unsafe { FileTimeToLocalFileTime(&partes(aqui), &mut la) } == 0 {
        return 0;
    }
    ((u64::from(la.dwHighDateTime) << 32 | u64::from(la.dwLowDateTime)) as i64 - aqui as i64) / 600_000_000
}

/// O dia do calendário (a conta `civil_from_days`, de Howard Hinnant).
fn calendario(segundos: i64) -> [i64; 6] {
    let (dias, resto) = (segundos.div_euclid(86_400), segundos.rem_euclid(86_400));
    let z = dias + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 };
    [yoe + era * 400 + i64::from(mes <= 2), mes, doy - (153 * mp + 2) / 5 + 1, resto / 3_600, resto % 3_600 / 60, resto % 60]
}

/// A pasta de uma vaga que o Tequila deixava para apagar depois (`<vaga>.gone`): ela também é guardada.
pub(super) fn guarda_sobra(sobra: PathBuf, nome: &str) {
    if let Err(e) = guarda_vaga(&sobra, nome, &Patience::of(std::time::Duration::from_secs(1))) {
        tracing::warn!("saves: {}: fica onde está, não deu para guardar: {e}", sobra.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hora_e_a_do_calendario() {
        assert_eq!(calendario(0), [1970, 1, 1, 0, 0, 0]);
        assert_eq!(calendario(1_796_747_999), [2026, 12, 8, 16, 39, 59]);
        assert_eq!(calendario(951_868_740), [2000, 2, 29, 23, 59, 0]);
        assert_eq!(hora("20261209-1200"), Some(("20261209-1200".into(), 1)));
        assert_eq!(hora("20261209-1200-12"), Some(("20261209-1200".into(), 12)));
        assert!(hora("20261209").is_none() && hora("20261209-1200x").is_none() && hora("linha-v264-20261209-1200").is_none());
    }

    #[test]
    fn a_poda_so_conta_o_que_conhece() {
        let pasta = std::env::temp_dir().join(format!("favela-poda-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pasta);
        let faz = |nome: String| std::fs::create_dir_all(pasta.join(nome)).unwrap();
        (1..=12).for_each(|n| faz(format!("v{n}-20261209-1200")));
        // (Os mais velhos de todos, e nenhum deles é nosso.)
        faz("outra-linha-v1-20200101-0000".into());
        faz("minhas-notas".into());
        poda(&pasta, |nome| {
            let (versao, resto) = nome.split_once('-')?;
            Some((hora(resto)?, super::super::saves::version(versao)?))
        });
        let mut ficou = nomes(&pasta);
        ficou.sort();
        assert_eq!(ficou.len(), FICAM + 2, "{ficou:?}");
        assert!(ficou.contains(&"outra-linha-v1-20200101-0000".to_owned()) && ficou.contains(&"minhas-notas".to_owned()));
        assert!(!ficou.contains(&"v1-20261209-1200".to_owned()) && !ficou.contains(&"v2-20261209-1200".to_owned()) && ficou.contains(&"v3-20261209-1200".to_owned()));
        std::fs::remove_dir_all(pasta).unwrap();
    }
}
