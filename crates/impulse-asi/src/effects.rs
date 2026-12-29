use crate::config::Config;

/// Target indices observed in VODKA's pad apply slot (`0x1402D6085`).
pub const TARGET_L2: u32 = 2;
pub const TARGET_R2: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerEffect {
    Off,
    /// Kind 3: constant resistance from `start_pos` (`0..=9`) with `strength` (`0..=8`).
    Feedback {
        start_pos: u8,
        strength: u8,
    },
    /// Kind 4: weapon trigger break between `start_pos` (`2..=7`) and `end_pos` (`<= 8`) with `strength` (`0..=8`).
    Weapon {
        start_pos: u8,
        end_pos: u8,
        strength: u8,
    },
    /// Kind 7: 10-zone feedback strengths (`0..=8`).
    MultiFeedback {
        zones: [u8; 10],
    },
    /// Kind 8: linear slope from `start_strength` to `end_strength` over `start_pos..=end_pos`.
    SlopeFeedback {
        start_pos: u8,
        end_pos: u8,
        start_strength: u8,
        end_strength: u8,
    },
    /// Kinds 5 and 9: vibrating trigger effect at `frequency_hz` with 10-zone amplitudes (`0..=8`).
    Vibration {
        frequency_hz: u8,
        amplitudes: [u8; 10],
    },
}

impl Default for TriggerEffect {
    fn default() -> Self {
        Self::Off
    }
}

/// Decodes a raw DualSense effect kind (`2..=9`) and 11 parameter bytes (`+0x10..+0x1A`)
/// matching the jump table verified in VODKA (`0x1402D60F3..0x1402D70AE`).
/// Zero-strength or zero-amplitude effects normalize directly to `TriggerEffect::Off`.
pub fn decode_effect(kind: u32, params: &[u8; 11]) -> Option<TriggerEffect> {
    match kind {
        2 => Some(TriggerEffect::Off),
        3 => {
            if params[1] == 0 {
                Some(TriggerEffect::Off)
            } else {
                Some(TriggerEffect::Feedback {
                    start_pos: params[0],
                    strength: params[1],
                })
            }
        }
        4 => {
            if params[2] == 0 {
                Some(TriggerEffect::Off)
            } else {
                Some(TriggerEffect::Weapon {
                    start_pos: params[0],
                    end_pos: params[1],
                    strength: params[2],
                })
            }
        }
        5 => {
            // Verified at `0x1402D638B..0x1402D659F` & `0x1402D709E`:
            // `params[0]` = start_pos (0..=9), `params[1]` = amplitude, `params[2]` = frequency_hz -> HID mode 0x26.
            let start = (params[0] as usize).min(9);
            let amp = params[1];
            let frequency_hz = params[2];
            if amp == 0 || frequency_hz == 0 {
                return Some(TriggerEffect::Off);
            }
            let mut amplitudes = [0u8; 10];
            for slot in &mut amplitudes[start..] {
                *slot = amp;
            }
            Some(TriggerEffect::Vibration {
                frequency_hz,
                amplitudes,
            })
        }
        6 => None, // No-op in VODKA jump table (`0x1402D5E5D`)
        7 => {
            if params[0..10].iter().all(|&z| z == 0) {
                Some(TriggerEffect::Off)
            } else {
                let mut zones = [0u8; 10];
                zones.copy_from_slice(&params[0..10]);
                Some(TriggerEffect::MultiFeedback { zones })
            }
        }
        8 => {
            if params[2] == 0 && params[3] == 0 {
                Some(TriggerEffect::Off)
            } else {
                Some(TriggerEffect::SlopeFeedback {
                    start_pos: params[0],
                    end_pos: params[1],
                    start_strength: params[2],
                    end_strength: params[3],
                })
            }
        }
        9 => {
            let frequency_hz = params[0];
            if frequency_hz == 0 || params[1..11].iter().all(|&a| a == 0) {
                return Some(TriggerEffect::Off);
            }
            let mut amplitudes = [0u8; 10];
            amplitudes.copy_from_slice(&params[1..11]);
            Some(TriggerEffect::Vibration {
                frequency_hz,
                amplitudes,
            })
        }
        _ => None,
    }
}

/// Per-trigger runtime state used to turn static resistance curves, weapon breaks,
/// and DualSense trigger vibration into crisp, non-flat Xbox Impulse Trigger haptics.
#[derive(Debug, Default, Clone)]
pub struct TriggerRuntime {
    last_epoch: u64,
    prev_pull: f64,
    prev_resist_level: f64,
    hold_level: f64,
    bite_pulse_remaining_s: f64,
    bite_peak: f64,
    weapon_broken: bool,
    weapon_pulse_remaining_s: f64,
    vib_phase: f64,
    steady_for: f64,
    anchor: f64,
    road_level: f64,
}

impl TriggerRuntime {
    pub fn reset(&mut self) {
        *self = Self {
            last_epoch: self.last_epoch,
            ..Self::default()
        };
    }

    /// Synchronizes per-trigger effect transition epoch so rapid `Off -> Weapon`
    /// same-frame resets from the game always re-arm the trigger snap even if
    /// the worker thread wakes after the second transition.
    pub fn sync_epoch(&mut self, epoch: u64) {
        if self.last_epoch != epoch {
            self.steady_for = 0.;
            // A parameter change while holding the wall is not another shot.
            // A skipped transition can contain an Off -> Weapon cycle.
            if epoch.wrapping_sub(self.last_epoch) > 1 {
                self.reset();
            }
            self.last_epoch = epoch;
        }
    }

    /// Evaluates the current Xbox Impulse Trigger intensity (`0.0..=1.0`) from an active
    /// DualSense trigger effect, current trigger pull (`0.0..=1.0`), frame delta, and config.
    pub fn evaluate(
        &mut self,
        effect: TriggerEffect,
        trigger_pull: f64,
        dt_s: f64,
        intensity_scale: f64,
        cfg: &Config,
    ) -> f64 {
        if !cfg.enabled || intensity_scale <= 0.0 {
            self.reset();
            return 0.0;
        }

        // A road or impact effect may have a non-zero amplitude in zone
        // zero. A released trigger must also cancel any outstanding pulse.
        if !trigger_pull.is_finite() || trigger_pull <= cfg.rest_deadzone {
            self.reset();
            return 0.0;
        }
        let pull = trigger_pull.clamp(0.0, 1.0);
        let dt_s = dt_s.clamp(0.0, 1.0);
        // An abandoned effect must not buzz indefinitely on a stuck axis.
        if (pull - self.anchor).abs() > 0.025 {
            self.anchor = pull;
            self.steady_for = 0.;
        } else {
            self.steady_for += dt_s;
        }
        if self.steady_for >= 45.0 {
            return 0.;
        }
        let pull_speed = ((pull - self.prev_pull) / dt_s.max(0.001)).clamp(0.0, 8.0);
        self.prev_pull = pull;

        let position = pull * 9.0;
        let zone = (position.round() as usize).min(9);
        if !matches!(effect, TriggerEffect::Vibration { .. }) {
            self.vib_phase = 0.0;
            self.road_level = 0.;
        }

        let raw = match effect {
            TriggerEffect::Off => {
                self.reset();
                0.0
            }
            TriggerEffect::Feedback {
                start_pos,
                strength,
            } => {
                self.weapon_broken = false;
                self.weapon_pulse_remaining_s = 0.0;
                if strength == 0 {
                    self.clear_resistance();
                    0.0
                } else {
                    let start = (start_pos as usize).min(9);
                    let level = if zone >= start {
                        strength_to_curved(strength, cfg)
                    } else {
                        0.0
                    };
                    self.evaluate_resistance(level, pull_speed, dt_s, cfg)
                }
            }
            TriggerEffect::MultiFeedback { zones } => {
                self.weapon_broken = false;
                self.weapon_pulse_remaining_s = 0.0;
                let s = zones[zone];
                let level = if s == 0 {
                    0.0
                } else {
                    strength_to_curved(s, cfg)
                };
                self.evaluate_resistance(level, pull_speed, dt_s, cfg)
            }
            TriggerEffect::SlopeFeedback {
                start_pos,
                end_pos,
                start_strength,
                end_strength,
            } => {
                self.weapon_broken = false;
                self.weapon_pulse_remaining_s = 0.0;
                let start = (start_pos as usize).min(8);
                let end = (end_pos as usize).clamp(start + 1, 9);
                let level = if zone < start {
                    0.0
                } else {
                    let t = ((position - start as f64) / (end - start) as f64).clamp(0.0, 1.0);
                    let s0 = strength_to_curved(start_strength, cfg);
                    let s1 = strength_to_curved(end_strength, cfg);
                    s0 + (s1 - s0) * t
                };
                self.evaluate_resistance(level, pull_speed, dt_s, cfg)
            }
            TriggerEffect::Weapon {
                start_pos,
                end_pos,
                strength,
            } => {
                self.clear_resistance();
                if strength == 0 {
                    self.weapon_broken = false;
                    self.weapon_pulse_remaining_s = 0.0;
                    0.0
                } else {
                    let start = (start_pos as usize).clamp(2, 7);
                    let end = (end_pos as usize).clamp(start + 1, 8);
                    let curved = strength_to_curved(strength, cfg);
                    let total_s = (f64::from(cfg.weapon_pulse_ms) / 1000.0).clamp(0.025, 0.200);
                    let peak = (0.42 + 0.58 * curved).min(1.0);
                    let wall = end as f64 - 0.5;
                    // A small release margin prevents repeated kicks from sensor noise.
                    if position < wall - 0.18 {
                        self.weapon_broken = false;
                    }
                    if zone < start {
                        self.weapon_pulse_remaining_s = 0.0;
                        0.0
                    } else if zone >= end && !self.weapon_broken {
                        self.weapon_broken = true;
                        self.weapon_pulse_remaining_s = total_s;
                        peak
                    } else if self.weapon_pulse_remaining_s > 0.0 {
                        self.weapon_pulse_remaining_s =
                            (self.weapon_pulse_remaining_s - dt_s).max(0.0);
                        // A short spin-up plateau followed by a continuous decay.
                        peak * smoothstep(self.weapon_pulse_remaining_s / (0.92 * total_s))
                    } else if zone < end && !self.weapon_broken {
                        let start_edge = start as f64 - 0.5;
                        let travel = (position - start_edge) / (wall - start_edge);
                        curved * cfg.resistance_scale * (0.32 + 0.42 * smoothstep(travel))
                    } else {
                        0.0
                    }
                }
            }
            TriggerEffect::Vibration {
                frequency_hz,
                amplitudes,
            } => {
                self.clear_resistance();
                self.weapon_broken = false;
                self.weapon_pulse_remaining_s = 0.0;
                if frequency_hz == 0 {
                    0.0
                } else {
                    let amp = amplitudes[zone];
                    if amp == 0 {
                        self.vib_phase = 0.0;
                        self.road_level = 0.;
                        0.0
                    } else {
                        let eff_hz = map_erm_frequency(frequency_hz);
                        let phase = self.vib_phase;
                        self.vib_phase = (phase + dt_s * eff_hz).fract();
                        // Round off each hit and keep a silent interval between hits.
                        let pulse = smoothstep((0.62 - phase) / 0.42);
                        let target = strength_to_curved(amp, cfg);
                        if self.road_level == 0. {
                            self.road_level = target;
                        } else {
                            self.road_level +=
                                (target - self.road_level) * (1. - (-dt_s / 0.035).exp());
                        }
                        self.road_level * pulse * cfg.vibration_scale
                    }
                }
            }
        };

        (raw * intensity_scale).clamp(0.0, 1.0)
    }

    fn clear_resistance(&mut self) {
        self.prev_resist_level = 0.0;
        self.hold_level = 0.0;
        self.bite_pulse_remaining_s = 0.0;
        self.bite_peak = 0.0;
    }

    fn evaluate_resistance(&mut self, level: f64, pull_speed: f64, dt_s: f64, cfg: &Config) -> f64 {
        if cfg.resistance_scale <= 0.0 || level <= 0.0 {
            self.clear_resistance();
            return 0.0;
        }

        let bite_s = f64::from(cfg.bite_pulse_ms.clamp(15, 150)) / 1000.0;
        let delta = level - self.prev_resist_level;
        self.prev_resist_level = level;
        if delta > 0.04 && pull_speed > 0.0 && (self.bite_pulse_remaining_s <= dt_s || delta > 0.25)
        {
            self.bite_pulse_remaining_s = bite_s;
            self.bite_peak = (level + 0.40 * delta).min(1.0);
        } else {
            self.bite_pulse_remaining_s = (self.bite_pulse_remaining_s - dt_s).max(0.0);
        }

        // Smooth the ten discrete resistance zones. Release a little faster than attack.
        let motion = (pull_speed * 0.04).min(0.16);
        let target = level * (0.80 + motion);
        let tau = if target > self.hold_level {
            0.034
        } else {
            0.020
        };
        self.hold_level += (target - self.hold_level) * (1.0 - (-dt_s / tau).exp());
        let accent = self.bite_peak * smoothstep(self.bite_pulse_remaining_s / bite_s);
        (self.hold_level.max(accent) * cfg.resistance_scale).min(1.0)
    }
}

fn smoothstep(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Perceptual curve with configurable ERM spin-up floor (`erm_floor`) and exponent (`curve_exponent`):
/// keeps DualSense strengths `1..=3` clearly tangible on trigger ERM motors while still scaling up to `8`.
fn strength_to_curved(strength: u8, cfg: &Config) -> f64 {
    if strength == 0 {
        return 0.0;
    }
    let norm = f64::from(strength.min(8)) / 8.0;
    let floor = cfg.erm_floor.clamp(0.0, 0.60);
    floor + (1.0 - floor) * norm.powf(cfg.curve_exponent.clamp(0.40, 2.00))
}

/// Maps DualSense VCA frequency (`1..=255 Hz`) into ERM-distinguishable pulse cadences (`3.5..=18.5 Hz`).
fn map_erm_frequency(frequency_hz: u8) -> f64 {
    let hz = f64::from(frequency_hz.max(1));
    if hz <= 12.0 {
        hz.max(3.5)
    } else {
        12.0 + ((hz - 12.0).sqrt() * 0.9).min(6.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_hold_stops_and_rearms_on_motion() {
        let mut rt = TriggerRuntime::default();
        let cfg = Config::default();
        let effect = TriggerEffect::Feedback {
            start_pos: 1,
            strength: 5,
        };
        for _ in 0..47 {
            rt.evaluate(effect, 0.8, 1., 1., &cfg);
        }
        assert_eq!(rt.evaluate(effect, 0.801, 0.004, 1., &cfg), 0.);
        assert!(rt.evaluate(effect, 0.6, 0.004, 1., &cfg) > 0.);
    }

    #[test]
    fn off_effect_returns_zero() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let v = rt.evaluate(TriggerEffect::Off, 0.8, 0.016, 1.0, &cfg);
        assert_eq!(v, 0.0);
    }

    #[test]
    fn disabled_config_forces_zero() {
        let mut cfg = Config::default();
        cfg.enabled = false;
        let mut rt = TriggerRuntime::default();
        let eff = TriggerEffect::Feedback {
            start_pos: 0,
            strength: 8,
        };
        assert_eq!(rt.evaluate(eff, 0.5, 0.016, 1.0, &cfg), 0.0);
    }

    #[test]
    fn zero_resistance_cancels_bite_without_muting_other_effects() {
        let mut cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let wall = TriggerEffect::Feedback {
            start_pos: 0,
            strength: 8,
        };
        assert!(rt.evaluate(wall, 0.5, 0.004, 1.0, &cfg) > 0.0);
        cfg.resistance_scale = 0.0;
        assert_eq!(rt.evaluate(wall, 0.5, 0.004, 1.0, &cfg), 0.0);
        let vib = TriggerEffect::Vibration {
            frequency_hz: 20,
            amplitudes: [8; 10],
        };
        assert!(rt.evaluate(vib, 0.5, 0.004, 1.0, &cfg) > 0.0);
        assert_eq!(rt.evaluate(wall, 0.5, 0.004, 1.0, &cfg), 0.0);
    }

    #[test]
    fn idle_baseline_multifeedback_is_silent_at_rest() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let eff = TriggerEffect::MultiFeedback { zones: [1; 10] };
        assert_eq!(rt.evaluate(eff, 0.0, 0.004, 1.0, &cfg), 0.0);
        for _ in 0..12 {
            let _ = rt.evaluate(eff, 0.0, 0.004, 1.0, &cfg);
        }
        assert_eq!(rt.evaluate(eff, 0.0, 0.004, 1.0, &cfg), 0.0);
    }

    #[test]
    fn multifeedback_step_up_produces_tactile_bite_above_steady() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let eff = TriggerEffect::MultiFeedback {
            zones: [1, 1, 1, 6, 6, 6, 6, 6, 6, 6],
        };
        let _ = rt.evaluate(eff, 0.1, 0.05, 1.0, &cfg);
        let bite = rt.evaluate(eff, 0.45, 0.05, 1.0, &cfg);
        for _ in 0..10 {
            let _ = rt.evaluate(eff, 0.45, 0.016, 1.0, &cfg);
        }
        let steady = rt.evaluate(eff, 0.45, 0.016, 1.0, &cfg);
        assert!(bite > steady);
        assert!(steady > 0.35);
    }

    #[test]
    fn weapon_breaks_crisp_and_rearms_below_end() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let eff = TriggerEffect::Weapon {
            start_pos: 2,
            end_pos: 5,
            strength: 8,
        };
        assert_eq!(rt.evaluate(eff, 0.0, 0.016, 1.0, &cfg), 0.0);
        let wall = rt.evaluate(eff, 0.35, 0.016, 1.0, &cfg);
        assert!(wall > 0.3 && wall < 0.9);
        let snap = rt.evaluate(eff, 0.70, 0.016, 1.0, &cfg);
        assert_eq!(snap, 1.0);
        let after_snap = rt.evaluate(eff, 0.75, 0.120, 1.0, &cfg);
        assert_eq!(after_snap, 0.0);

        // Partial release below `end_pos` (without releasing past `start_pos`) re-arms the break.
        let _ = rt.evaluate(eff, 0.40, 0.016, 1.0, &cfg);
        let second_snap = rt.evaluate(eff, 0.70, 0.016, 1.0, &cfg);
        assert_eq!(second_snap, 1.0);
    }

    #[test]
    fn release_silences_road_effects_even_with_a_nonzero_first_zone() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let road = TriggerEffect::Vibration {
            frequency_hz: 40,
            amplitudes: [8; 10],
        };
        assert!(rt.evaluate(road, 0.6, 0.004, 1.0, &cfg) > 0.);
        for pull in [0., cfg.rest_deadzone, f64::NAN, f64::INFINITY] {
            assert_eq!(rt.evaluate(road, pull, 0.004, 1.0, &cfg), 0.);
        }
        assert!(rt.evaluate(road, 0.5, 0.004, 1.0, &cfg) > 0.);
    }

    #[test]
    fn vibration_decodes_and_drops_to_zero_between_pulses() {
        let params = [40, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8];
        let eff = decode_effect(9, &params).unwrap();
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let high = rt.evaluate(eff, 0.5, 0.004, 1.0, &cfg);
        let mut saw_zero = false;
        for _ in 0..30 {
            if rt.evaluate(eff, 0.5, 0.004, 1.0, &cfg) == 0.0 {
                saw_zero = true;
                break;
            }
        }
        assert_eq!(high, cfg.vibration_scale);
        assert!(saw_zero);
    }

    #[test]
    fn kind5_decodes_frequency_as_vibration() {
        let params = [3, 6, 18, 0, 0, 0, 0, 0, 0, 0, 0];
        let eff = decode_effect(5, &params).unwrap();
        assert_eq!(
            eff,
            TriggerEffect::Vibration {
                frequency_hz: 18,
                amplitudes: [0, 0, 0, 6, 6, 6, 6, 6, 6, 6],
            }
        );
    }

    #[test]
    fn weapon_rearms_when_epoch_advances_after_off_cycle() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let eff = TriggerEffect::Weapon {
            start_pos: 2,
            end_pos: 6,
            strength: 2,
        };
        rt.sync_epoch(1);
        let snap1 = rt.evaluate(eff, 1.0, 0.016, 1.0, &cfg);
        assert!(snap1 > 0.6);
        assert_eq!(rt.evaluate(eff, 1.0, 0.120, 1.0, &cfg), 0.0);

        // Simulate same-frame `Off -> Weapon` bump while trigger stays pulled.
        rt.sync_epoch(3);
        let snap2 = rt.evaluate(eff, 1.0, 0.016, 1.0, &cfg);
        assert!(snap2 > 0.5);
    }

    #[test]
    fn resistance_is_quiet_at_rest_and_cancels_immediately_on_release() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let wall = TriggerEffect::MultiFeedback { zones: [8; 10] };
        assert_eq!(rt.evaluate(wall, 0.0, 0.004, 1.0, &cfg), 0.0);
        assert!(rt.evaluate(wall, 0.4, 0.004, 1.0, &cfg) > 0.0);
        assert_eq!(rt.evaluate(wall, 0.01, 0.004, 1.0, &cfg), 0.0);
    }

    #[test]
    fn weapon_has_a_smooth_tail_and_rejects_threshold_jitter() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let shot = TriggerEffect::Weapon {
            start_pos: 2,
            end_pos: 5,
            strength: 8,
        };
        let mut prev = rt.evaluate(shot, 0.51, 0.004, 1.0, &cfg);
        let mut tail_steps = 0;
        for i in 0..30 {
            let pull = if i % 2 == 0 { 0.495 } else { 0.505 };
            let value = rt.evaluate(shot, pull, 0.004, 1.0, &cfg);
            assert!(value <= prev);
            if value < prev {
                tail_steps += 1;
            }
            prev = value;
        }
        assert!(tail_steps > 8);
        assert_eq!(prev, 0.0);
    }

    #[test]
    fn weapon_strength_update_does_not_fire_a_second_kick() {
        let cfg = Config::default();
        let mut rt = TriggerRuntime::default();
        let weapon = |strength| TriggerEffect::Weapon {
            start_pos: 2,
            end_pos: 6,
            strength,
        };
        rt.sync_epoch(1);
        assert!(rt.evaluate(weapon(8), 1.0, 0.004, 1.0, &cfg) > 0.0);
        rt.sync_epoch(2);
        assert_eq!(rt.evaluate(weapon(6), 1.0, 0.22, 1.0, &cfg), 0.0);
    }

    #[test]
    fn held_resistance_is_stable_across_polling_rates() {
        let cfg = Config::default();
        let mut values = Vec::new();
        for hz in [125, 250, 500] {
            let mut rt = TriggerRuntime::default();
            let effect = TriggerEffect::Feedback {
                start_pos: 0,
                strength: 6,
            };
            for _ in 0..hz {
                let v = rt.evaluate(effect, 0.7, 1.0 / f64::from(hz), 1.0, &cfg);
                assert!((0.0..=1.0).contains(&v));
            }
            values.push(rt.evaluate(effect, 0.7, 0.004, 1.0, &cfg));
        }
        assert!(values[0] > 0.0);
        assert!(values
            .windows(2)
            .all(|pair| (pair[0] - pair[1]).abs() < 1e-6));
    }

    #[test]
    fn zero_strength_effects_normalize_to_off() {
        let zeros = [0u8; 11];
        assert_eq!(decode_effect(3, &zeros), Some(TriggerEffect::Off));
        assert_eq!(decode_effect(4, &zeros), Some(TriggerEffect::Off));
        assert_eq!(
            decode_effect(5, &[0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            Some(TriggerEffect::Off)
        );
        assert_eq!(decode_effect(7, &zeros), Some(TriggerEffect::Off));
        assert_eq!(
            decode_effect(8, &[2, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            Some(TriggerEffect::Off)
        );
        assert_eq!(
            decode_effect(9, &[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            Some(TriggerEffect::Off)
        );
    }

    #[test]
    fn decode_handles_all_known_kinds() {
        let params = [2, 6, 14, 8, 1, 2, 3, 4, 5, 6, 7];
        assert_eq!(decode_effect(2, &params), Some(TriggerEffect::Off));
        assert!(matches!(
            decode_effect(3, &params),
            Some(TriggerEffect::Feedback { .. })
        ));
        assert!(matches!(
            decode_effect(4, &params),
            Some(TriggerEffect::Weapon { .. })
        ));
        assert!(matches!(
            decode_effect(5, &params),
            Some(TriggerEffect::Vibration {
                frequency_hz: 14,
                ..
            })
        ));
        assert_eq!(decode_effect(6, &params), None);
        assert!(matches!(
            decode_effect(7, &params),
            Some(TriggerEffect::MultiFeedback { .. })
        ));
        assert!(matches!(
            decode_effect(8, &params),
            Some(TriggerEffect::SlopeFeedback { .. })
        ));
        assert!(matches!(
            decode_effect(9, &params),
            Some(TriggerEffect::Vibration { .. })
        ));
    }
}
