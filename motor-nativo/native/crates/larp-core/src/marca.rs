//! O nome que o jogador vê. Os textos das línguas vêm do Tequila como são, para que uma atualização dele entre sem conflito; aqui, na compilação, o nome
//! do projeto vira o deste motor. (`build.rs` usa este arquivo.) Dos arquivos, pastas e comandos só mudam os
//! que aqui têm outro nome ([`ARQUIVOS`]); as variáveis ficam como estão; os créditos e as
//! licenças não passam por aqui.

/// Como o motor se chama para quem joga.
pub const MOTOR: &str = "Motor FAVELA";

/// Os arquivos, a pasta e o comando que aqui têm outro nome de verdade.
const ARQUIVOS: [(&str, &str); 6] = [
    ("\\TEQUILA", "\\FAVELA"),
    ("\\Tequila", "\\FAVELA"),
    ("tequila-controls-export.ini", "favela-controls-export.ini"),
    ("tequila-controls-export-*.ini", "favela-controls-export-*.ini"),
    ("tequila.exe", "favela-motor.exe"),
    ("`tequila get-", "`favela-motor get-"),
];

/// `texto` com o nome deste motor.
pub fn marca(texto: &str) -> String {
    const DELES: [(&str, &str); 3] = [("Tequila", MOTOR), ("TEQUILA", "MOTOR FAVELA"), ("tequila", MOTOR)];
    // (O chinês não separa as palavras.)
    let solto = |c: Option<char>| c.is_none_or(|c| if c.is_alphanumeric() { !c.is_ascii() && !c.is_lowercase() } else { !matches!(c, '_' | '-' | '/' | '\\' | '`') });
    let texto = &ARQUIVOS.iter().fold(texto.to_owned(), |texto, (deles, nosso)| texto.replace(deles, nosso));
    let mut fora = String::with_capacity(texto.len());
    let mut resto = texto.as_str();
    while let Some(c) = resto.chars().next() {
        let achou = DELES.iter().find(|(deles, _)| resto.starts_with(deles) && solto(fora.chars().next_back()));
        // (Um ponto que não acaba a frase é de um arquivo: `tequila.exe`.)
        // (O alemão, o checo e o polonês põem até duas letras no fim do nome: saem com ele.)
        let depois = achou.map(|(deles, _)| &resto[deles.len()..]).map(|depois| {
            let sem = depois.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            if depois.len() - sem.len() <= 2 { sem } else { depois }
        });
        let depois = depois.filter(|depois| {
            let mut segue = depois.chars();
            match segue.next() {
                Some('.') => segue.next().is_none_or(|c| !c.is_alphanumeric()),
                // (`Tequila-Ordner`, e não `tequila-controls.ini`.)
                Some('-') => segue.next().is_some_and(char::is_uppercase),
                c => solto(c),
            }
        });
        if let (Some((_, nosso)), Some(depois)) = (achou, depois) {
            fora.push_str(nosso);
            resto = depois;
        } else {
            fora.push(c);
            resto = &resto[c.len_utf8()..];
        }
    }
    fora
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_nome_muda_nos_textos_e_nao_nos_arquivos() {
        for (deles, nosso) in [
            ("Tequila's own warp. Tequila.", "Motor FAVELA's own warp. Motor FAVELA."),
            ("TEQUILA SETTINGS", "MOTOR FAVELA SETTINGS"),
            ("tequila (own pacing)", "Motor FAVELA (own pacing)"),
            ("TEQUILA 设置", "MOTOR FAVELA 设置"),
            ("在Tequila中", "在Motor FAVELA中"),
            ("Tequilas Ordner, v Tequilau.", "Motor FAVELA Ordner, v Motor FAVELA."),
            ("Tequila-Ordner", "Motor FAVELA-Ordner"),
            ("TEQUILA_HOME, tequila.exe, `tequila get-fsr`", "TEQUILA_HOME, favela-motor.exe, `favela-motor get-fsr`"),
            ("PICTURES\\TEQUILA tequila-controls-export.ini", "PICTURES\\FAVELA favela-controls-export.ini"),
            ("to tequila-controls-export-*.ini next to", "to favela-controls-export-*.ini next to"),
            ("图片\\TEQUILA", "图片\\FAVELA"),
            ("", ""),
        ] {
            assert_eq!(marca(deles), nosso);
        }
    }
}
