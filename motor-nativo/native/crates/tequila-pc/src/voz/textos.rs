//! The reader's words for a menu, as the FAVELA engine's own menu has them: in Portuguese, else in English, as there. In a file of its own so
//! that the catalogs of `locales/`, which every other text is in, stay as they are.

/// Key, Portuguese, English; by the key.
const TEXTOS: &[(&str, &str, &str)] = &[
    ("own.subtitle_reader.about", "\"Windows\" fala sem internet e sem custo. \"IA local\" é a recomendada: uma voz neural baixada no launcher, só em português, também sem internet. \"Nuvem\" usa a sua conta da ElevenLabs, configurada no launcher: o texto de cada legenda sai do PC e pode ter custo. Se a nuvem falha ou demora, a voz do Windows lê a fala.", "\"Windows\" speaks with no internet and at no cost. \"Local AI\" is the recommended one: a neural voice downloaded in the launcher, in Portuguese only, also with no internet. \"Cloud\" uses your own ElevenLabs account, set up in the launcher: the text of each subtitle leaves the PC and may cost. If the cloud fails or is late, Windows' voice reads the line."),
    ("own.subtitle_reader.cloud", "nuvem", "cloud"),
    ("own.subtitle_reader.label", "Voz que lê", "Voice that reads"),
    ("own.subtitle_reader.local", "IA local", "local AI"),
    ("own.subtitle_reader.off", "desligada", "off"),
    ("own.subtitle_reader.status.limit", "O limite de gasto da nuvem acabou. A voz do Windows está lendo.", "The cloud's spending limit was reached. Windows' voice is reading."),
    ("own.subtitle_reader.status.network", "A nuvem não respondeu a tempo. A voz do Windows está lendo.", "The cloud did not answer in time. Windows' voice is reading."),
    ("own.subtitle_reader.status.next_start", "Começa a ler na próxima vez que o jogo abrir. O exemplo já toca agora.", "Starts reading the next time the game opens. The sample plays now."),
    ("own.subtitle_reader.status.no_key", "Falta a chave da nuvem no launcher. A voz do Windows está lendo.", "The cloud's key is missing in the launcher. Windows' voice is reading."),
    ("own.subtitle_reader.status.no_local", "A voz local não abriu. A voz do Windows está lendo.", "The local voice did not open. Windows' voice is reading."),
    ("own.subtitle_reader.status.no_voice", "O Windows não tem voz neste idioma. O launcher mostra como instalar uma.", "Windows has no voice in this language. The launcher shows how to install one."),
    ("own.subtitle_reader.status.quiet", "Calada pela tecla. Aperte de novo para ela voltar a ler.", "Quiet by its key. Press it again and it reads."),
    ("own.subtitle_reader.status.ready", "Pronta.", "Ready."),
    ("own.subtitle_reader.status.stopped", "A voz parou de funcionar. Escolha outra, ou abra o jogo de novo pelo launcher.", "The voice stopped working. Choose another, or open the game again from the launcher."),
    ("own.subtitle_reader.status.unavailable", "Esta versão do jogo não é a que a leitura conhece. Nada é lido.", "This version of the game is not one the reader knows. Nothing is read."),
    ("own.subtitle_reader.windows", "Windows", "Windows"),
    ("own.subtitle_reader_duck.about", "Quanto fica das vozes do jogo enquanto a legenda é lida. Música e efeitos não mudam. 100 % não abaixa nada.", "What is left of the game's voices while a subtitle is read. Music and effects stay as they are. 100 % turns nothing down."),
    ("own.subtitle_reader_duck.label", "Volume das falas originais durante a leitura", "Original voices while reading"),
    ("own.subtitle_reader_key.about", "Um toque cala a voz na hora, outro a faz ler de novo. Segurar repete a última fala. Se um mod, a foto ou o painel de desempenho usa a mesma tecla, ela fica com eles, e a voz não ouve o toque.", "One press quiets the voice at once, another lets it read again. Holding it repeats the last line. If a mod, the screenshots or the performance panel has the same key, it is theirs, and the voice does not hear it."),
    ("own.subtitle_reader_key.f1", "F1", "F1"),
    ("own.subtitle_reader_key.f2", "F2", "F2"),
    ("own.subtitle_reader_key.f3", "F3", "F3"),
    ("own.subtitle_reader_key.f4", "F4", "F4"),
    ("own.subtitle_reader_key.f5", "F5", "F5"),
    ("own.subtitle_reader_key.f7", "F7", "F7"),
    ("own.subtitle_reader_key.label", "Tecla da leitura", "Reading key"),
    ("own.subtitle_reader_key.off", "nenhuma", "none"),
    ("own.subtitle_reader_speed.about", "Quão rápido a voz fala. Quando a próxima legenda já está esperando, ela acelera sozinha para não ficar para trás.", "How fast the voice speaks. With the next subtitle already waiting it goes faster by itself, not to fall behind."),
    ("own.subtitle_reader_speed.label", "Velocidade da leitura", "Reading speed"),
    ("own.subtitle_reader_voices.about", "\"Uma para cada\" dá a cada personagem uma voz ou um tom diferente, conforme as vozes que existem. Nenhuma imita os atores.", "\"One for each\" gives each character another voice or pitch, as far as there are voices. None imitates the actors."),
    ("own.subtitle_reader_voices.each", "uma para cada", "one for each"),
    ("own.subtitle_reader_voices.label", "Vozes dos personagens", "Characters' voices"),
    ("own.subtitle_reader_voices.one", "a mesma para todos", "the same for all"),
    ("own.subtitle_reader_volume.about", "O volume da voz que lê, separado do volume do jogo.", "The volume of the voice that reads, apart from the game's."),
    ("own.subtitle_reader_volume.label", "Volume da leitura", "Reading volume"),
    ("own.subtitle_reader_what.about", "As falas, as falas e o objetivo da missão, ou também as caixas de ajuda. Menus nunca são lidos.", "The spoken lines, those and the mission's objective, or the help boxes too. Menus are never read."),
    ("own.subtitle_reader_what.all", "falas, objetivos e ajuda", "lines, objectives and help"),
    ("own.subtitle_reader_what.label", "O que é lido", "What is read"),
    ("own.subtitle_reader_what.objectives", "falas e objetivos", "lines and objectives"),
    ("own.subtitle_reader_what.speech", "falas", "spoken lines"),
    ("controle.reader.about", "Uma voz lê cada legenda assim que ela aparece, também nas cenas, no idioma dos textos do jogo. As legendas do jogo precisam estar ligadas.", "A voice reads each subtitle as it appears, in cutscenes too, in the language of the game's texts. The game's own subtitles must be on."),
    ("controle.reader.label", "Ler as legendas em voz alta", "Read the subtitles aloud"),
    ("controle.reader.sample.about", "Toca uma frase inventada com a voz escolhida acima. Na nuvem, a frase conta no seu limite de gasto só na primeira vez.", "Plays an invented sentence in the voice chosen above. With the cloud, the sentence counts towards your spending limit only the first time."),
    ("controle.reader.sample.label", "Ouvir exemplo", "Hear a sample"),
    ("controle.reader.sample.off", "Escolha uma voz primeiro.", "Choose a voice first."),
    ("controle.reader.sample.value", "tocar", "play"),
];

fn acha(chave: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    TEXTOS.iter().find(|t| t.0 == chave)
}

#[cfg(test)]
pub fn tem(chave: &str) -> bool {
    acha(chave).is_some_and(|t| !t.1.is_empty() && !t.2.is_empty())
}

/// The text of `chave` in the menu's language; one that is not here is the catalogs'.
pub fn texto(chave: &str) -> &str {
    match acha(chave) {
        Some(t) if larp_core::i18n::language() == "pt-BR" => t.1,
        Some(t) => t.2,
        None => larp_core::i18n::text(chave),
    }
}
