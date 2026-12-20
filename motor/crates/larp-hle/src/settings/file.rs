//! The settings file: an ini of `key = value` lines under `[section]`
//! headers, with `;` or `#` comments. Kept as its lines, so that a value
//! changed from the menu replaces its one line and every comment stays.

use larp_game::settings::{Page, SETTINGS, Setting, When};

#[derive(Clone)]
pub(super) struct File {
    lines: Vec<String>,
}

/// One `key = value` line: its number (from 1), the key and the value,
/// trimmed, without an inline comment.
pub(super) struct Entry<'a> {
    pub(super) line: usize,
    pub(super) key: &'a str,
    pub(super) value: &'a str,
}

/// A line's key and value, if it is a `key = value` line.
fn entry(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, value) = t.split_once('=')?;
    let value = value.split([';', '#']).next().unwrap_or("");
    Some((key.trim(), value.trim()))
}

/// The section of the menu's own keys (`super::MENU_KEYS`): the pad's chord
/// that opens it, the mods kept on top.
pub(super) const MENU_SECTION: &str = "menu";

/// The section a page's options are in.
pub(super) fn section(page: Page) -> &'static str {
    match page {
        Page::Picture => "picture",
        Page::Untested => "untested",
        Page::Experiments => "experimentos",
    }
}

impl File {
    pub(super) fn parse(text: &str) -> File {
        // A byte order mark (an editor's "UTF-8 with BOM") would otherwise
        // stay on the first line and hide its key, as `controls.ini` skips it.
        File {
            lines: text.trim_start_matches('\u{FEFF}').lines().map(str::to_owned).collect(),
        }
    }

    /// Lines that are not entries, comments, blank or a section header.
    pub(super) fn strays(&self) -> impl Iterator<Item = usize> + '_ {
        self.lines.iter().enumerate().filter_map(|(i, l)| {
            let t = l.trim();
            let plain = t.is_empty()
                || t.starts_with([';', '#'])
                || (t.starts_with('[') && t.ends_with(']'));
            (!plain && entry(l).is_none()).then_some(i + 1)
        })
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        self.lines.iter().enumerate().filter_map(|(i, l)| {
            entry(l).map(|(key, value)| Entry {
                line: i + 1,
                key,
                value,
            })
        })
    }

    /// `key = value` in place of the key's last line; a key the file does
    /// not have goes at the end of its section, a section it does not have
    /// at the end of the file.
    pub(super) fn set(&mut self, key: &str, value: &str, page: Page) {
        self.set_in(key, value, section(page));
    }

    /// [`File::set`] for a key of section `section` (the menu's own keys,
    /// [`MENU_SECTION`]).
    pub(super) fn set_in(&mut self, key: &str, value: &str, section: &str) {
        let line = format!("{key} = {value}");
        if let Some(i) = self
            .lines
            .iter()
            .rposition(|l| entry(l).is_some_and(|(k, _)| k == key))
        {
            self.lines[i] = line;
            return;
        }
        let header = format!("[{section}]");
        match self.lines.iter().position(|l| l.trim() == header) {
            Some(start) => {
                // After the section's last entry, or its header.
                let end = self.lines[start + 1..]
                    .iter()
                    .position(|l| l.trim().starts_with('['))
                    .map_or(self.lines.len(), |n| start + 1 + n);
                let after = (start + 1..end)
                    .rev()
                    .find(|&i| entry(&self.lines[i]).is_some())
                    .unwrap_or(start);
                self.lines.insert(after + 1, line);
            }
            None => {
                self.lines.push(String::new());
                self.lines.push(header);
                self.lines.push(line);
            }
        }
    }

    /// FAVELA (13/12): every `key = value` line of this file set into `other`
    /// under the section it is in here (a line before any header: under
    /// `[picture]`), as [`File::set_in`] sets one. For the lines changed
    /// while the file on the disk could not be read, put into the disk's
    /// text when it can (`super::write_file`).
    pub(super) fn put_into(&self, other: &mut File) {
        let mut section = section(Page::Picture).to_owned();
        for l in &self.lines {
            let t = l.trim();
            if t.starts_with('[') && t.ends_with(']') {
                section = t[1..t.len() - 1].trim().to_owned();
            } else if let Some((key, value)) = entry(l) {
                other.set_in(key, value, &section);
            }
        }
    }

    pub(super) fn text(&self) -> String {
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }
}

/// The values an option takes, for its comment and for a warning.
pub(super) fn values(setting: &Setting) -> String {
    let numbers: Vec<Option<i64>> = setting
        .choices
        .iter()
        .map(|c| c.text.parse::<i64>().ok().filter(|&n| n as f64 == c.value))
        .collect();
    let consecutive = numbers.len() > 4
        && numbers.iter().all(Option::is_some)
        && numbers
            .windows(2)
            .all(|w| w[1].unwrap() == w[0].unwrap() + 1);
    if consecutive {
        return format!(
            "default, {} to {}",
            setting.choices[0].text,
            setting.choices[setting.choices.len() - 1].text
        );
    }
    let mut out = String::from("default");
    for c in setting.choices {
        out.push_str(", ");
        out.push_str(c.text);
    }
    out
}

/// When a change takes effect, as the file's comments say it (always English).
pub(super) fn when(when: When) -> String {
    match when {
        When::Now => "Takes effect at once.".into(),
        When::Reset => "Takes effect at once: the title makes its renderer's resources again.".into(),
        When::Start(why) => format!("Takes effect at the next start ({why})."),
    }
}

/// Localised version of [`when`] for the F10 overlay menu.
pub(super) fn when_localized(when: When) -> String {
    match when {
        When::Now => larp_core::i18n::text("menu.effect.now").to_owned(),
        When::Reset => larp_core::i18n::text("menu.effect.reset").to_owned(),
        When::Start(why) => larp_core::i18n::format("menu.effect.start", &[&localize_start_reason(why)]),
    }
}

fn localize_start_reason(why: &str) -> &str {
    let key = match why {
        "the title makes its window and back buffers at this size once, at start" => "setting.start_reason.resolution",
        "no hook of the condition of the settings manager's update" => "setting.start_reason.no_update_hook",
        "neither DLSS nor FSR is there, or no hook of the title's frame reset" => "setting.start_reason.no_upscaler_or_reset",
        "the title asks which console it runs on once, at start" => "setting.start_reason.console",
        "the shaders are made with or without rays once, at start" => "setting.start_reason.host_rt",
        larp_game::settings::FRAME_GENERATION_BACKEND_WHEN => "setting.start_reason.fg_backend",
        "the game's code is changed before it runs, once, at start" => "setting.start_reason.code_patch",
        larp_game::settings::REFLECTION_QUALITY_WHEN => "setting.start_reason.reflections",
        larp_game::settings::HDR_WHEN => "setting.start_reason.hdr",
        larp_game::settings::EXPERIMENT_WHEN => return "a chave do experimento é lida uma vez, ao abrir",
        _ => return why,
    };
    larp_core::i18n::text(key)
}

/// The file as it is written when there is none: every option at its
/// default, which leaves the title's own values.
pub(super) fn default_text() -> String {
    let mut out = String::from(
        "; The compatibility layer's settings for this title: the title's graphics settings, which the
; console build has no menu for, and the layer's own options.
;
; `default` leaves the title's own value (the layer's, for one of the layer's options): with every key at
; default this file changes nothing. The menu over the game (F10) shows the same options and writes
; each change here at once, keeping these comments. An environment variable that sets the same thing
; (each option's comment names it) wins over this file. Unknown keys and values not listed are
; reported in the log and ignored.
",
    );
    for page in [Page::Picture, Page::Untested, Page::Experiments] {
        out.push('\n');
        match page {
            Page::Picture => out.push_str("; Settings whose effect was read in the title's code.\n"),
            Page::Untested => out.push_str(
                "; Untested: settings the title reads whose effect on this host is not known. Quality levels:\n\
                 ; low, medium, high, ultra.\n",
            ),
            Page::Experiments => out.push_str(
                "; Experimentos (FAVELA): chaves em medição, desligadas; cada uma ligada vira a variável LARP_* dela\n\
                 ; no início da próxima abertura (uma variável já definida no ambiente vence).\n",
            ),
        }
        out.push_str(&format!("[{}]\n", section(page)));
        for s in SETTINGS.iter().filter(|s| s.page == page) {
            out.push('\n');
            out.push_str(&format!("; {}. {}\n", s.label, s.about));
            let mut tail = format!("Values: {}. {}", values(s), when(s.when));
            if let Some(var) = s.env {
                tail.push_str(&format!(" {var} wins over it."));
            }
            out.push_str(&format!("; {tail}\n"));
            out.push_str(&format!("{} = default\n", s.key));
        }
    }
    // The layer's own keys (`super::LAYER_KEYS`), not in the menu.
    out.push_str(
        "\n; Layer settings read at startup.\n\
         [layer]\n\
         \n\
         ; Pipeline cache folder. Where compiled pipelines (the driver's blobs) and the lists of the title's\n\
         ; pipelines are kept, in place of the `pipelines` folder of the cache. A path with `;` or `#` in it\n\
         ; cannot be written here (the variable takes any).\n\
         ; Values: default, a folder's path. Takes effect at the next start. LARP_PIPELINE_CACHE_DIR wins over it.\n\
         pipeline_cache_dir = default\n\
         \n\
         ; Keep warmed graphics pipelines resident in system RAM. Enable only on PCs with 64 GB\n\
         ; or more of installed system RAM and sufficient commit headroom.\n\
         ; Values: default (off), off, on. Takes effect at the next start. LARP_KEEP_GRAPHICS_PIPELINES wins.\n\
         keep_graphics_pipelines = default\n",
    );
    // The menu's own keys (`super::MENU_KEYS`), written by the menu.
    out.push_str(
        "\n; The F10 menu's own keys: its Controle tab writes them.\n\
         [menu]\n\
         \n\
         ; The buttons of a pad held together that open and close the menu (F10 always does): their names\n\
         ; joined with `+` (menu, view, a, b, x, y, up, down, left, right, lb, rb, ls, rs, lt, rt; and the\n\
         ; PlayStation's options, create, cross, circle, square, triangle, l1, r1, l3, r3, l2, r2), or off.\n\
         ; Values: default (view+menu), off, two or three buttons. Takes effect at once.\n\
         menu_chord = default\n\
         \n\
         ; How long the chord is held before the menu opens, in milliseconds.\n\
         ; Values: default (300), 0 to 5000. Takes effect at once.\n\
         menu_chord_hold = default\n\
         \n\
         ; The mods kept on top of the menu's mods tab, by their keys, in their order (the menu pins and\n\
         ; unpins them with R3 or Insert).\n\
         ; Values: default, off (none), mods' keys joined with `,`. Takes effect at once.\n\
         mods_favorites = default\n\
         \n\
         ; The small window of mods (F10 > Mods extremos > Janelinha, or Controle > Atalhos rapidos):\n\
         ; the key that opens and closes it. F6 also lets the mouse go, F8 is sixm's, F9 the counter's,\n\
         ; F12 the photos'.\n\
         ; Values: default (off), off, F1 to F9, F11, F12, Insert, Home, End, PageUp, PageDown, Num0 to\n\
         ; Num9, NumDivide, NumMultiply, NumMinus, NumPlus. Takes effect at once.\n\
         mods_window_key = default\n\
         \n\
         ; Where it is on the screen. Values: default (right), right, left. Takes effect at once.\n\
         mods_window_side = default\n\
         \n\
         ; The pad's buttons that open it: a shoulder held, then down; or View/Select or Menu/Start held\n\
         ; alone (a short press still reaches the game).\n\
         ; Values: default (off), off, rb+down, lb+down, hold-view, hold-menu. Takes effect at once.\n\
         mods_window_pad = default\n\
         \n\
         ; How long View or Menu is held alone, in milliseconds. Values: default (1000), 500, 1000, 1500.\n\
         mods_window_hold = default\n\
         \n\
         ; The ping beside the fps counter in an online session (the Rede tab's switch).\n\
         ; Values: default (off), off, on. Takes effect at once.\n\
         online_ping = default\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reflections_start_reason_has_a_text() {
        // vodka v0.7.0 (ad61e457, issue #931): the menu says why reflections wait for the
        // next start in the player's language, as it does for the other reasons.
        let key = "setting.start_reason.reflections";
        assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no text");
        assert!(localize_start_reason(larp_game::settings::REFLECTION_QUALITY_WHEN) == larp_core::i18n::text(key));
    }

    #[test]
    fn a_byte_order_mark_does_not_hide_the_first_line() {
        // Notepad's "UTF-8 with BOM" and PowerShell 5's `-Encoding UTF8`
        // start the file with U+FEFF.
        let file = File::parse("\u{FEFF}upscaler = fsr ; comment\n[picture]\nreflex = on\n");
        let entries: Vec<(&str, &str)> = file.entries().map(|e| (e.key, e.value)).collect();
        assert_eq!(entries, [("upscaler", "fsr"), ("reflex", "on")]);
        assert_eq!(file.strays().count(), 0);

        let commented = File::parse("\u{FEFF}; The settings\n[picture]\n");
        assert_eq!(commented.strays().count(), 0);
    }

    #[test]
    fn a_key_of_the_menus_own_goes_to_its_section_and_stays_there() {
        let mut file = File::parse("[picture]\nreflex = on\n");
        file.set_in("menu_chord", "y+up", MENU_SECTION);
        assert_eq!(file.text(), "[picture]\nreflex = on\n\n[menu]\nmenu_chord = y+up\n");
        file.set_in("menu_chord", "off", MENU_SECTION);
        file.set_in("menu_chord_hold", "600", MENU_SECTION);
        file.set("reflex", "off", Page::Picture);
        assert_eq!(file.text(), "[picture]\nreflex = off\n\n[menu]\nmenu_chord = off\nmenu_chord_hold = 600\n");
        // The file written when there is none has the section, each key at default.
        let default = File::parse(&default_text());
        for key in ["menu_chord", "menu_chord_hold", "mods_favorites"] {
            assert!(default.entries().any(|e| e.key == key && e.value == "default"), "{key}");
        }
    }
}
