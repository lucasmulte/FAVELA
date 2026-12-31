//! The PS5 build's trigger effects as the title builds them, and the
//! DualSense's 11 bytes for each. The kinds and their values (bytes from the
//! object's +0x10) are the PS5 handler's; the encodings are the pad's own.
//! Ported from lobomfz/VIctory-xmem#273 (`pad_effects.rs`, `dualsense.rs`).

/// How strong the adaptive triggers are (`LARP_DS_TRIGGER_STRENGTH`), in percent of the title's own effect: FAVELA's own engine has it so
/// (`gameinput/playstation/ps5_trigger.rs`, GPL-3.0-or-later). It scales resistance and vibration amplitude, keeps each active zone above
/// nought, and lets the triggers go at 0. The four strengths there were before are values of it, with the very same effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Intensity(u8);

impl Intensity {
    pub(super) const STRONG: Self = Self(100);
    pub(super) const OFF: Self = Self(0);

    /// `percent` of the title's effect, 100 at most.
    pub(super) fn of(percent: u8) -> Self {
        Self(percent.min(100))
    }

    #[cfg(test)]
    pub(super) fn parse(raw: Option<&str>) -> Self {
        raw.and_then(percent).map_or(Self::STRONG, Self::of)
    }

    /// Of a zone's 1 to 8, never less than 1; at 100 as it is. (Not for [`Self::OFF`].)
    fn scale_strength(self, strength: u8) -> u8 {
        let s = u16::from(strength.clamp(1, 8));
        ((s * u16::from(self.0) + 50) / 100).clamp(1, 8) as u8
    }
}

/// What a strength's text means: a number of percent, with or without `%`, or one of the words from before it was one. None: neither, `same` too.
pub fn percent(text: &str) -> Option<u8> {
    let text = text.trim();
    let is = |words: &[&str]| words.iter().any(|w| text.eq_ignore_ascii_case(w));
    if is(&["strong"]) {
        return Some(100);
    }
    if is(&["medium", "mid"]) {
        return Some(67);
    }
    if is(&["weak", "low"]) {
        return Some(33);
    }
    if is(&["off", "false", "none"]) {
        return Some(0);
    }
    let number = text.strip_suffix('%').unwrap_or(text).trim_end().parse::<f32>().ok().filter(|n| n.is_finite())?;
    Some(number.clamp(0.0, 100.0).round() as u8)
}

/// Scales an encoded 11-byte DualSense trigger payload (`0x21` Feedback,
/// `0x25` Weapon, `0x26` Vibration) by `intensity`.
///
/// - 100 % returns `effect` unchanged (or stronger, by [`set_trigger_boost`]).
/// - 0 % returns `[0; 11]` so the pad loop releases any active trigger (`0x05`).
/// - Between them each active zone's 1..=8 strength is scaled while keeping
///   every active zone >= 1 so active effects never accidentally latch at 0.
pub(super) fn scale_encoded(mut effect: [u8; 11], intensity: Intensity) -> [u8; 11] {
    if effect[0] == 0 {
        return effect;
    }
    if intensity == Intensity::STRONG {
        let step = boost_step();
        return if step == 0 { effect } else { boost(effect, step) };
    }
    if intensity == Intensity::OFF {
        return [0u8; 11];
    }
    match effect[0] {
        0x21 | 0x26 => {
            let active = u16::from_le_bytes([effect[1], effect[2]]);
            let packed = u32::from_le_bytes([effect[3], effect[4], effect[5], effect[6]]);
            let mut scaled = 0u32;
            for zone in 0..10 {
                if active & (1u16 << zone) != 0 {
                    let s = (((packed >> (3 * zone)) & 7) as u8) + 1;
                    let next = intensity.scale_strength(s);
                    scaled |= u32::from(next.saturating_sub(1) & 7) << (3 * zone);
                }
            }
            effect[3..7].copy_from_slice(&scaled.to_le_bytes());
        }
        0x25 => {
            let s = (effect[3] & 7) + 1;
            effect[3] = intensity.scale_strength(s).saturating_sub(1) & 7;
        }
        _ => {}
    }
    effect
}

/// Stronger than the PS5 (GIN TONIC AMERICA / VODKA 0.9.2's Trigger Strength
/// 11 to 20, `gameinput/ps5_trigger.rs`, GPL-3.0-or-later), on top of
/// 100 %: `LARP_DS_TRIGGER_BOOST` is `0`-`10` steps past the title's
/// effect (`10`, `max` or `full`: the controller's full strength), or VODKA's
/// own level `11`-`20`. Unset or anything else: as the title has them.
pub(super) fn parse_boost(raw: Option<&str>) -> u8 {
    let Some(val) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return 0;
    };
    if val.eq_ignore_ascii_case("max") || val.eq_ignore_ascii_case("full") {
        return 10;
    }
    match val.parse::<u8>() {
        Ok(n @ 0..=10) => n,
        Ok(n @ 11..=20) => n - 10,
        _ => 0,
    }
}

/// The steps now; `u8::MAX` until first read from `LARP_DS_TRIGGER_BOOST`.
static STEP: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);

fn boost_step() -> u8 {
    use std::sync::atomic::Ordering::Relaxed;
    match STEP.load(Relaxed) {
        u8::MAX => {
            let step = parse_boost(std::env::var("LARP_DS_TRIGGER_BOOST").ok().as_deref());
            if step > 0 {
                tracing::info!(step, "adaptive triggers: {step} steps stronger than the PS5 (LARP_DS_TRIGGER_BOOST)");
            }
            STEP.store(step, Relaxed);
            step
        }
        step => step,
    }
}

/// Triggers above PS5 from now on, in [`parse_boost`]'s words (the menu's row).
pub fn set_trigger_boost(word: &str) {
    STEP.store(parse_boost(Some(word)), std::sync::atomic::Ordering::Relaxed);
}

/// Trigger Strength above 10, `step` 1 to 10 of the way past the title's
/// effect: each active zone goes up from its own strength; zones the title
/// leaves free stay free. Resistance (`0x21`) and weapon (`0x25`) effects go
/// up to the controller's full 8 of 8 at 20; vibration (`0x26`) only half the
/// way there (gentler, so it doesn't get harsh or loud), its frequency kept.
/// The steps are even where the effect has at least ten steps of room in all;
/// with less room each level adds one until it is full. So every level above
/// 10 holds more than the one before, or the effect is already full.
fn boost(mut effect: [u8; 11], step: u8) -> [u8; 11] {
    let step = step.min(10);
    match effect[0] {
        0x21 | 0x26 => {
            let active = u16::from_le_bytes([effect[1], effect[2]]);
            let mut packed = u32::from_le_bytes([effect[3], effect[4], effect[5], effect[6]]);
            let zones: Vec<(u32, u8)> =
                (0..10).filter(|z| active & (1 << z) != 0).map(|z| (z, (((packed >> (3 * z)) & 7) as u8) + 1)).collect();
            let room: Vec<u8> = zones
                .iter()
                .map(|&(_, s)| if effect[0] == 0x21 { 8 - s } else { (8 - s).div_ceil(2) })
                .collect();
            for (&(z, s), add) in zones.iter().zip(spread(&room, step)) {
                packed &= !(7 << (3 * z));
                packed |= u32::from((s + add - 1) & 7) << (3 * z);
            }
            effect[3..7].copy_from_slice(&packed.to_le_bytes());
        }
        0x25 => {
            let s = (effect[3] & 7) + 1;
            let add = spread(&[8 - s], step)[0];
            effect[3] = (effect[3] & !7) | ((s + add - 1) & 7);
        }
        _ => {}
    }
    effect
}

/// How much of each zone's `room` to add at `step` (1-10), all of it at 10.
/// The whole effect gets `step` tenths of its room (rounded), or one more
/// per step where it has less than ten; one at a time to the zone furthest
/// behind its share, the lower zone first, so no zone ever goes down from
/// one level to the next.
fn spread(room: &[u8], step: u8) -> Vec<u8> {
    let total: u32 = room.iter().map(|&r| u32::from(r)).sum();
    let step = u32::from(step.min(10));
    let add = if total >= 10 { (total * step + 5) / 10 } else { step.min(total) };
    let mut given = vec![0u8; room.len()];
    for _ in 0..add {
        let next = (0..room.len()).filter(|&i| given[i] < room[i]).min_by(|&a, &b| {
            // (given + 1) / room, compared without dividing.
            let behind = |x: usize, y: usize| (u32::from(given[x]) + 1) * u32::from(room[y]);
            behind(a, b).cmp(&behind(b, a)).then(a.cmp(&b))
        });
        match next {
            Some(i) => given[i] += 1,
            None => break,
        }
    }
    given
}

/// A trigger effect, as the title describes it (the PS5 build's modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trigger {
    Off,
    /// Resistance from `position` (0-9) on, `strength` 1-8.
    Feedback {
        position: u8,
        strength: u8,
    },
    /// Resistance between `start` (2-7) and `end` (start+1..=8) that gives way.
    Weapon {
        start: u8,
        end: u8,
        strength: u8,
    },
    /// Vibration from `position` (0-9) on.
    Vibration {
        position: u8,
        amplitude: u8,
        frequency: u8,
    },
    /// Resistance per zone, 0-8 each.
    MultiFeedback([u8; 10]),
    /// Vibration per zone, amplitude 0-8 each, at `frequency` Hz.
    MultiVibration {
        frequency: u8,
        amplitudes: [u8; 10],
    },
    /// Resistance rising (or falling) from `start` to `end`.
    Slope {
        start: u8,
        end: u8,
        start_strength: u8,
        end_strength: u8,
    },
}

/// The controller's 11 bytes for `effect`.
pub(super) fn encode(effect: Trigger) -> [u8; 11] {
    let mut out = [0u8; 11];
    let zones = |out: &mut [u8; 11], mode: u8, strengths: &[u8; 10]| {
        let (mut active, mut force) = (0u16, 0u32);
        for (i, &s) in strengths.iter().enumerate() {
            if s > 0 {
                active |= 1 << i;
                force |= u32::from((s.min(8) - 1) & 7) << (3 * i);
            }
        }
        if active == 0 {
            out[0] = 0x05;
            return;
        }
        out[0] = mode;
        out[1..3].copy_from_slice(&active.to_le_bytes());
        out[3..7].copy_from_slice(&force.to_le_bytes());
    };
    match effect {
        Trigger::Off => out[0] = 0x05,
        Trigger::Feedback { position, strength } => {
            let mut s = [0u8; 10];
            for z in s.iter_mut().skip(usize::from(position.min(9))) {
                *z = strength;
            }
            zones(&mut out, 0x21, &s);
        }
        Trigger::Weapon {
            start,
            end,
            strength,
        } => {
            let (start, end) = (start.clamp(2, 7), end.clamp(start.clamp(2, 7) + 1, 8));
            if strength == 0 {
                out[0] = 0x05;
            } else {
                let mask: u16 = (1 << start) | (1 << end);
                out[0] = 0x25;
                out[1..3].copy_from_slice(&mask.to_le_bytes());
                out[3] = (strength.min(8) - 1) & 7;
            }
        }
        Trigger::Vibration {
            position,
            amplitude,
            frequency,
        } => {
            let mut s = [0u8; 10];
            for z in s.iter_mut().skip(usize::from(position.min(9))) {
                *z = amplitude;
            }
            if frequency == 0 {
                out[0] = 0x05;
            } else {
                zones(&mut out, 0x26, &s);
                if out[0] == 0x26 {
                    out[9] = frequency;
                }
            }
        }
        Trigger::MultiFeedback(s) => zones(&mut out, 0x21, &s),
        Trigger::MultiVibration {
            frequency,
            amplitudes,
        } => {
            if frequency == 0 {
                out[0] = 0x05;
            } else {
                zones(&mut out, 0x26, &amplitudes);
                if out[0] == 0x26 {
                    out[9] = frequency;
                }
            }
        }
        Trigger::Slope {
            start,
            end,
            start_strength,
            end_strength,
        } => {
            let (start, end) = (start.min(8), end.clamp(start.min(8) + 1, 9));
            let slope =
                (f32::from(end_strength) - f32::from(start_strength)) / f32::from(end - start);
            let mut s = [0u8; 10];
            for (i, z) in s.iter_mut().enumerate() {
                let i = i as u8;
                if i >= start {
                    *z = if i <= end {
                        (f32::from(start_strength) + slope * f32::from(i - start)).round() as u8
                    } else {
                        end_strength
                    };
                }
            }
            zones(&mut out, 0x21, &s);
        }
    }
    out
}

/// The trigger effect of `kind` with the values `v` (the object from +0x10),
/// `None` for a kind that is not a trigger's.
pub(super) fn decode(kind: i32, v: &[u8; 16]) -> Option<Trigger> {
    Some(match kind {
        2 => Trigger::Off,
        3 => Trigger::Feedback {
            position: v[0],
            strength: v[1],
        },
        4 => Trigger::Weapon {
            start: v[0],
            end: v[1],
            strength: v[2],
        },
        5 => Trigger::Vibration {
            position: v[0],
            amplitude: v[1],
            frequency: v[2],
        },
        7 => Trigger::MultiFeedback(v[..10].try_into().unwrap()),
        8 => Trigger::Slope {
            start: v[0],
            end: v[1],
            start_strength: v[2],
            end_strength: v[3],
        },
        9 => Trigger::MultiVibration {
            frequency: v[0],
            amplitudes: v[1..11].try_into().unwrap(),
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_encodings() {
        assert_eq!(encode(Trigger::Off), [5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        // Weapon from 2 to 6 at full strength: the bytes tested on a pad.
        assert_eq!(
            encode(Trigger::Weapon {
                start: 2,
                end: 6,
                strength: 8
            }),
            [0x25, 0x44, 0x00, 0x07, 0, 0, 0, 0, 0, 0, 0]
        );
        // Vibration from zone 4, amplitude 8, 30 Hz: zones 4-9, 7 in each.
        let v = encode(Trigger::Vibration {
            position: 4,
            amplitude: 8,
            frequency: 30,
        });
        let force: u32 = (4..10).map(|z| 7u32 << (3 * z)).sum();
        assert_eq!(v[..3], [0x26, 0xf0, 0x03]);
        assert_eq!(u32::from_le_bytes(v[3..7].try_into().unwrap()), force);
        assert_eq!(v[9], 30);
        // Feedback from zone 5 at strength 3.
        let f = encode(Trigger::Feedback {
            position: 5,
            strength: 3,
        });
        assert_eq!(f[0], 0x21);
        assert_eq!(u16::from_le_bytes([f[1], f[2]]), 0b11_1110_0000);
        assert_eq!(
            u32::from_le_bytes(f[3..7].try_into().unwrap()),
            (5..10).map(|z| 2u32 << (3 * z)).sum()
        );
        // Per zone, as the title's multi-position effects send it.
        let m = encode(Trigger::MultiFeedback([0, 0, 0, 0, 0, 0, 2, 3, 2, 2]));
        assert_eq!(u16::from_le_bytes([m[1], m[2]]), 0b11_1100_0000);
        assert_eq!(encode(Trigger::MultiFeedback([0; 10]))[0], 0x05);
        // Vibration per zone: zones 7 and 8 at amplitudes 2 and 8, 40 Hz.
        let mv = encode(Trigger::MultiVibration {
            frequency: 40,
            amplitudes: [0, 0, 0, 0, 0, 0, 0, 2, 8, 0],
        });
        assert_eq!(mv[..3], [0x26, 0x80, 0x01]);
        assert_eq!(
            u32::from_le_bytes(mv[3..7].try_into().unwrap()),
            (1 << 21) | (7 << 24)
        );
        assert_eq!(mv[9], 40);
        assert_eq!(
            encode(Trigger::MultiVibration {
                frequency: 0,
                amplitudes: [8; 10]
            })[0],
            0x05
        );
        // A slope from 1 to 8 over zones 0-7.
        let s = encode(Trigger::Slope {
            start: 0,
            end: 7,
            start_strength: 1,
            end_strength: 8,
        });
        assert_eq!(u16::from_le_bytes([s[1], s[2]]), 0x3ff);
        assert_eq!(s[3] & 7, 0);
    }

    #[test]
    fn title_kinds_decode() {
        let mut v = [0u8; 16];
        v[..3].copy_from_slice(&[2, 6, 8]);
        assert_eq!(
            decode(4, &v),
            Some(Trigger::Weapon { start: 2, end: 6, strength: 8 })
        );
        let mut mv = [0u8; 16];
        mv[0] = 30;
        mv[8] = 4;
        mv[9] = 8;
        assert_eq!(
            decode(9, &mv),
            Some(Trigger::MultiVibration {
                frequency: 30,
                amplitudes: [0, 0, 0, 0, 0, 0, 0, 4, 8, 0]
            })
        );
        assert_eq!(decode(2, &v), Some(Trigger::Off));
        assert_eq!(decode(0, &v), None);
    }

    #[test]
    fn intensity_parser_trims_and_scales_encoded_effects() {
        let [strong, medium, weak, off] = [100, 67, 33, 0].map(Intensity::of);
        assert_eq!(Intensity::parse(None), strong);
        assert_eq!(Intensity::parse(Some("strong ")), strong);
        assert_eq!(Intensity::parse(Some(" Medium ")), medium);
        assert_eq!(Intensity::parse(Some("weak")), weak);
        assert_eq!(Intensity::parse(Some(" LOW ")), weak);
        assert_eq!(Intensity::parse(Some("off ")), off);
        assert_eq!(Intensity::parse(Some("0 ")), off);
        assert_eq!((percent("42"), percent(" 42 % "), percent("42.4"), percent("400"), percent("-3")), (Some(42), Some(42), Some(42), Some(100), Some(0)));
        assert_eq!((percent("same"), percent(""), percent("NaN"), percent("much")), (None, None, None, None));

        // Weapon strength 8 (encoded 7): strong 7, medium 4 (strength 5), weak 2 (strength 3), off let go.
        let weapon = encode(Trigger::Weapon { start: 2, end: 6, strength: 8 });
        assert_eq!(scale_encoded(weapon, strong), weapon);
        assert_eq!(scale_encoded(weapon, medium)[3], 4);
        assert_eq!(scale_encoded(weapon, weak)[3], 2);
        assert_eq!(scale_encoded(weapon, off), [0u8; 11]);

        // Multi-zone vibration preserves active mask and frequency while scaling each zone.
        let vib = encode(Trigger::MultiVibration {
            frequency: 42,
            amplitudes: [0, 0, 0, 0, 0, 0, 0, 2, 8, 0],
        });
        let med = scale_encoded(vib, medium);
        assert_eq!(med[0], 0x26);
        assert_eq!(&med[1..3], &vib[1..3]);
        assert_eq!(med[9], 42);
        let med_packed = u32::from_le_bytes(med[3..7].try_into().unwrap());
        assert_eq!((med_packed >> 21) & 7, 0); // strength 2 -> 1 (encoded 0)
        assert_eq!((med_packed >> 24) & 7, 4); // strength 8 -> 5 (encoded 4)

        let weak = scale_encoded(vib, weak);
        let weak_packed = u32::from_le_bytes(weak[3..7].try_into().unwrap());
        assert_eq!((weak_packed >> 21) & 7, 0); // active zone stays >= 1
        assert_eq!((weak_packed >> 24) & 7, 2); // strength 8 -> 3 (encoded 2)
    }

    /// The strengths there were before the percent, by the sums they had.
    #[test]
    fn the_strengths_from_before_are_values_of_the_percent() {
        for s in 1..=8u8 {
            let of = |percent| Intensity::of(percent).scale_strength(s);
            assert_eq!(of(100), s);
            assert_eq!(of(67), ((u16::from(s) * 2 + 1) / 3).clamp(1, 8) as u8, "medium of {s}");
            assert_eq!(of(33), ((u16::from(s) + 1) / 3).clamp(1, 8) as u8, "weak of {s}");
            // Never more at a smaller percent, and never let go before 0.
            assert!((1..100).all(|p| of(p) <= of(p + 1) && of(p) >= 1), "{s}");
        }
    }
}
