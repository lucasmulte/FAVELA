//! The PS5 build's trigger effects as the title builds them, and the
//! DualSense's 11 bytes for each. The kinds and their values (bytes from the
//! object's +0x10) are the PS5 handler's; the encodings are the pad's own.
//!
//! Ported from larpcity-larp (commit 076ed5d, `gameinput/ps5_trigger.rs`, by
//! MertBak), itself a port of lobomfz/VIctory-xmem#273 (`pad_effects.rs`,
//! `dualsense.rs`). GPL-3.0-or-later, like this crate.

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

/// FAVELA (M-C2): `effect` at `pct` percent of its strength (25 to 100, the
/// F10 menu's "trigger strength"): each force or amplitude scaled and
/// rounded, never below 1 where it was not 0 (an effect stays an effect),
/// frequencies and positions as they were. 100 changes nothing.
pub(super) fn scaled(effect: Trigger, pct: u8) -> Trigger {
    let pct = u32::from(pct.clamp(25, 100));
    if pct == 100 {
        return effect;
    }
    let s = |v: u8| if v == 0 { 0 } else { ((u32::from(v) * pct + 50) / 100).max(1) as u8 };
    match effect {
        Trigger::Off => Trigger::Off,
        Trigger::Feedback { position, strength } => Trigger::Feedback { position, strength: s(strength) },
        Trigger::Weapon { start, end, strength } => Trigger::Weapon { start, end, strength: s(strength) },
        Trigger::Vibration { position, amplitude, frequency } => {
            Trigger::Vibration { position, amplitude: s(amplitude), frequency }
        }
        Trigger::MultiFeedback(z) => Trigger::MultiFeedback(z.map(s)),
        Trigger::MultiVibration { frequency, amplitudes } => {
            Trigger::MultiVibration { frequency, amplitudes: amplitudes.map(s) }
        }
        Trigger::Slope { start, end, start_strength, end_strength } => {
            Trigger::Slope { start, end, start_strength: s(start_strength), end_strength: s(end_strength) }
        }
    }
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

    /// The 16 value bytes of an effect object, `head` first, zeros after.
    fn values(head: &[u8]) -> [u8; 16] {
        let mut v = [0u8; 16];
        v[..head.len()].copy_from_slice(head);
        v
    }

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
    fn every_title_kind_decodes_from_its_bytes() {
        // Kind 2: off, whatever the bytes.
        assert_eq!(decode(2, &values(&[2, 6, 8])), Some(Trigger::Off));
        // Kind 3: feedback (position, strength).
        assert_eq!(
            decode(3, &values(&[5, 3])),
            Some(Trigger::Feedback {
                position: 5,
                strength: 3
            })
        );
        // Kind 4: weapon (start, end, strength).
        assert_eq!(
            decode(4, &values(&[2, 6, 8])),
            Some(Trigger::Weapon {
                start: 2,
                end: 6,
                strength: 8
            })
        );
        // Kind 5: vibration (position, amplitude, frequency).
        assert_eq!(
            decode(5, &values(&[4, 8, 30])),
            Some(Trigger::Vibration {
                position: 4,
                amplitude: 8,
                frequency: 30
            })
        );
        // Kind 7: ten per-zone strengths.
        assert_eq!(
            decode(7, &values(&[0, 0, 0, 0, 0, 0, 2, 3, 2, 2, 0xAA])),
            Some(Trigger::MultiFeedback([0, 0, 0, 0, 0, 0, 2, 3, 2, 2]))
        );
        // Kind 8: slope (start, end, start strength, end strength).
        assert_eq!(
            decode(8, &values(&[0, 7, 1, 8])),
            Some(Trigger::Slope {
                start: 0,
                end: 7,
                start_strength: 1,
                end_strength: 8
            })
        );
        // Kind 9: frequency, then ten per-zone amplitudes.
        assert_eq!(
            decode(9, &values(&[30, 0, 0, 0, 0, 0, 0, 0, 4, 8, 0])),
            Some(Trigger::MultiVibration {
                frequency: 30,
                amplitudes: [0, 0, 0, 0, 0, 0, 0, 4, 8, 0]
            })
        );
        // Not trigger kinds: the colour (1), the motors' (0), anything else.
        for kind in [0, 1, 6, 10, 11, 59, -1] {
            assert_eq!(decode(kind, &values(&[2, 6, 8])), None, "kind {kind}");
        }
    }

    #[test]
    fn decoded_bytes_encode_to_the_pad_s_report() {
        // A title weapon object (kind 4, bytes 2 6 8) is the 0x25 the pad
        // was tested with, not the release the float reading made of it.
        let weapon = encode(decode(4, &values(&[2, 6, 8])).unwrap());
        assert_eq!(weapon, [0x25, 0x44, 0x00, 0x07, 0, 0, 0, 0, 0, 0, 0]);
        // Zero strength or zero frequency releases cleanly (#875).
        assert_eq!(encode(decode(4, &values(&[2, 6, 0])).unwrap())[0], 0x05);
        assert_eq!(encode(decode(5, &values(&[0, 8, 0])).unwrap())[0], 0x05);
        assert_eq!(encode(decode(5, &values(&[0, 0, 40])).unwrap())[0], 0x05);
    }

    /// M-C2: the strength scales forces and amplitudes, keeps an effect an
    /// effect, and leaves 100 % alone.
    #[test]
    fn forca_dos_gatilhos_escala_sem_apagar() {
        let full = Trigger::Feedback { position: 2, strength: 8 };
        assert_eq!(scaled(full, 100), full);
        assert_eq!(scaled(full, 50), Trigger::Feedback { position: 2, strength: 4 });
        assert_eq!(scaled(Trigger::Feedback { position: 0, strength: 1 }, 25), Trigger::Feedback { position: 0, strength: 1 });
        assert_eq!(scaled(full, 0), Trigger::Feedback { position: 2, strength: 2 }, "below 25 is 25");
        assert_eq!(
            scaled(Trigger::MultiVibration { frequency: 40, amplitudes: [0, 8, 4, 0, 0, 0, 0, 0, 0, 2] }, 50),
            Trigger::MultiVibration { frequency: 40, amplitudes: [0, 4, 2, 0, 0, 0, 0, 0, 0, 1] }
        );
        assert_eq!(scaled(Trigger::Off, 30), Trigger::Off);
        assert_eq!(scaled(Trigger::Weapon { start: 2, end: 6, strength: 8 }, 75), Trigger::Weapon { start: 2, end: 6, strength: 6 });
    }
}
