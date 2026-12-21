//! A scene's anchor (FAVELA 19/12): the player put at a place of the route's
//! and held there through the scene, so that two runs of one save draw the
//! same scene (the save alone does not: the player may stand in the room in
//! one run and outside in the next). What the route asks ([`Anchor`]), what
//! the title says of the player ([`Reached`], read twice a second by the
//! camera's job) and whether the one is the other ([`verdict`]). Pure here;
//! the moving is [`super::camera`]'s, with what the mods already use: the
//! player's own function for it (a teleport's) and the byte that holds it
//! still.
//!
//! Interior or exterior is the title's own word
//! (`GET_INTERIOR_FROM_ENTITY` and `IS_VALID_INTERIOR`): never proven in
//! FAVELA before, so what they give is in the result whether asked or not.

/// Where the player must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Interior,
    Exterior,
}

impl Place {
    pub fn word(self) -> &'static str {
        match self {
            Place::Interior => "interior",
            Place::Exterior => "exterior",
        }
    }
}

/// What a scene asks of the player.
#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    /// Where it stands, as the title keeps a person's place (about a metre
    /// above the ground: the `pos=` of the mods' `observe` line).
    pub player: [f32; 3],
    /// The way it faces, in degrees (0 north, 90 west).
    pub heading: Option<f32>,
    /// How far from there it may be.
    pub tolerance_m: f32,
    pub place: Option<Place>,
    /// The player is seen (else hidden, as the camera route hides it).
    pub show: bool,
}

/// What the title says of the player and of what it renders.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reached {
    pub pos: Option<[f32; 3]>,
    /// In degrees, as [`Anchor::heading`].
    pub heading: Option<f32>,
    pub in_vehicle: Option<bool>,
    /// The ground loaded under the player.
    pub ground: Option<f32>,
    /// The interior the title has the player in, its own number.
    pub interior: Option<i32>,
    /// Whether that number is an interior, and whether it is loaded.
    pub inside: Option<bool>,
    pub interior_ready: Option<bool>,
    pub room: Option<u32>,
    /// The camera that rendered, and its rotation as the title gives it.
    pub camera: Option<[f32; 3]>,
    pub camera_rot: Option<[f32; 3]>,
}

/// The ground may be this far under the player's place.
const GROUND_WITHIN_M: f32 = 3.0;
/// How far off the heading asked the player may face, where it decides the
/// view (the gameplay camera).
pub const HEADING_WITHIN: f32 = 10.0;

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The turn between two headings (degrees), without its side.
pub fn turn(a: f32, b: f32) -> f32 {
    ((b - a + 540.0).rem_euclid(360.0) - 180.0).abs()
}

impl Anchor {
    /// How far `r` is from where this asks.
    pub fn distance(&self, r: &Reached) -> Option<f32> {
        r.pos.map(|p| distance(p, self.player))
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"jogador\":{},\"rumo\":{},\"tolerancia_m\":{},\"local\":{},\"mostrar_jogador\":{}}}",
            vector(Some(self.player)),
            float(self.heading),
            self.tolerance_m,
            self.place.map_or("null".into(), |p| format!("\"{}\"", p.word())),
            self.show
        )
    }
}

fn float(f: Option<f32>) -> String {
    f.filter(|f| f.is_finite()).map_or("null".into(), |f| format!("{f:.3}"))
}

fn vector(v: Option<[f32; 3]>) -> String {
    v.filter(|v| v.iter().all(|c| c.is_finite())).map_or("null".into(), |[x, y, z]| format!("[{x:.3},{y:.3},{z:.3}]"))
}

fn word<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or("null".into(), |v| v.to_string())
}

impl Reached {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"jogador\":{},\"rumo\":{},\"em_veiculo\":{},\"chao_z\":{},\"interior\":{},\"dentro\":{},\"interior_pronto\":{},\"sala\":{},\
             \"camera\":{},\"camera_rot\":{}}}",
            vector(self.pos),
            float(self.heading),
            word(self.in_vehicle),
            float(self.ground),
            word(self.interior),
            word(self.inside),
            word(self.interior_ready),
            word(self.room),
            vector(self.camera),
            vector(self.camera_rot)
        )
    }
}

/// Whether the title has the player as `a` asks; else why not. `faces`: the
/// heading decides the view (no script camera), so it must be as asked too.
pub fn verdict(a: &Anchor, r: &Reached, faces: bool) -> Result<(), String> {
    if r.in_vehicle == Some(true) {
        return Err("o personagem esta num veiculo (a ancora so move a pe)".into());
    }
    let Some(pos) = r.pos else { return Err("posicao do personagem ilegivel".into()) };
    let far = distance(pos, a.player);
    if !far.is_finite() || far > a.tolerance_m {
        return Err(format!(
            "personagem em ({:.2}, {:.2}, {:.2}), a {far:.2} m da ancora (tolerancia {} m)",
            pos[0], pos[1], pos[2], a.tolerance_m
        ));
    }
    match (a.place, r.inside) {
        (None, _) => {}
        (Some(p), None) => return Err(format!("o titulo nao disse se o personagem esta num interior (pedido: {})", p.word())),
        (Some(Place::Interior), Some(false)) => return Err("pedido interior, mas o titulo tem o personagem no exterior".into()),
        (Some(Place::Interior), Some(true)) if r.interior_ready == Some(false) => return Err("o interior ainda nao carregou".into()),
        (Some(Place::Exterior), Some(true)) => {
            return Err(format!("pedido exterior, mas o titulo tem o personagem no interior {}", r.interior.unwrap_or(0)));
        }
        _ => {}
    }
    // (Inside, the probe may say nothing: the title's own "ready" counts there.)
    if a.place == Some(Place::Exterior) {
        match r.ground {
            None => return Err("o chao sob a ancora nao carregou".into()),
            Some(g) if (pos[2] - g).abs() > GROUND_WITHIN_M => {
                return Err(format!("o chao sob a ancora esta em z {g:.2}, o personagem em z {:.2}", pos[2]));
            }
            _ => {}
        }
    }
    if faces && let Some(want) = a.heading {
        match r.heading {
            None => return Err("rumo do personagem ilegivel".into()),
            Some(h) if turn(h, want) > HEADING_WITHIN => return Err(format!("personagem virado para {h:.1} graus (pedido {want:.1})")),
            _ => {}
        }
    }
    Ok(())
}

/// Whether the clock stands within two minutes of `want` (round midnight).
pub fn clock_fits(want: (u32, u32), now: (u32, u32)) -> bool {
    let (a, b) = (want.0 * 60 + want.1, now.0 * 60 + now.1);
    let d = a.abs_diff(b) % 1440;
    d.min(1440 - d) <= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motel() -> (Anchor, Reached) {
        (
            Anchor { player: [-5336.1, 3495.8, 66.7], heading: Some(119.0), tolerance_m: 0.5, place: Some(Place::Exterior), show: false },
            Reached {
                pos: Some([-5336.0, 3495.8, 66.7]),
                heading: Some(120.0),
                in_vehicle: Some(false),
                ground: Some(65.7),
                interior: Some(0),
                inside: Some(false),
                ..Reached::default()
            },
        )
    }

    #[test]
    fn a_player_where_the_anchor_says_is_reached() {
        let (a, r) = motel();
        assert_eq!(verdict(&a, &r, true), Ok(()));
        // Without a place asked, what the title says of interiors decides nothing.
        let any = Anchor { place: None, ..a };
        assert_eq!(verdict(&any, &Reached { inside: None, ground: None, ..r }, false), Ok(()));
    }

    #[test]
    fn the_room_of_the_save_is_not_the_street() {
        // (The 19/12 pair: one save, 6,400 draws in one run, 2,000 in the next.)
        let (a, r) = motel();
        let room = Reached { pos: Some([-5356.1, 3484.4, 66.6]), inside: Some(true), interior: Some(77), ..r };
        assert!(verdict(&a, &room, false).unwrap_err().contains("m da ancora"));
        let inside = Reached { inside: Some(true), interior: Some(77), ..r };
        assert!(verdict(&a, &inside, false).unwrap_err().contains("interior 77"));
        let wants_in = Anchor { place: Some(Place::Interior), ..a };
        assert!(verdict(&wants_in, &r, false).unwrap_err().contains("exterior"));
        let loading = Reached { interior_ready: Some(false), ..inside };
        assert!(verdict(&wants_in, &loading, false).unwrap_err().contains("nao carregou"));
        assert_eq!(verdict(&wants_in, &Reached { interior_ready: Some(true), ground: None, ..inside }, false), Ok(()));
    }

    #[test]
    fn what_cannot_be_read_is_not_reached() {
        let (a, r) = motel();
        for (bad, why) in [
            (Reached { pos: None, ..r }, "ilegivel"),
            (Reached { pos: Some([f32::NAN; 3]), ..r }, "ancora"),
            (Reached { in_vehicle: Some(true), ..r }, "veiculo"),
            (Reached { inside: None, ..r }, "nao disse"),
            (Reached { ground: None, ..r }, "nao carregou"),
            (Reached { ground: Some(40.0), ..r }, "z 40.00"),
        ] {
            let said = verdict(&a, &bad, false).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
        // The heading counts only where it decides the view.
        let turned = Reached { heading: Some(300.0), ..r };
        assert_eq!(verdict(&a, &turned, false), Ok(()));
        assert!(verdict(&a, &turned, true).unwrap_err().contains("300.0"));
        assert!(verdict(&a, &Reached { heading: None, ..r }, true).is_err());
    }

    #[test]
    fn headings_and_clocks_go_round() {
        assert!((turn(350.0, 10.0) - 20.0).abs() < 1e-3);
        assert!((turn(10.0, 350.0) - 20.0).abs() < 1e-3);
        assert!(clock_fits((0, 0), (23, 59)));
        assert!(clock_fits((13, 0), (13, 2)));
        assert!(!clock_fits((13, 0), (13, 3)));
        assert!(!clock_fits((13, 0), (15, 0)));
    }

    #[test]
    fn both_are_said_as_json() {
        use larp_gpu::achievements::json::parse;
        let (a, r) = motel();
        let v = parse(&a.to_json()).expect("JSON");
        assert_eq!(v.get("local").and_then(|s| s.as_str()), Some("exterior"));
        assert!(parse(&r.to_json()).is_some(), "{}", r.to_json());
        assert!(parse(&Reached { pos: Some([f32::NAN; 3]), ..Reached::default() }.to_json()).is_some());
    }
}
