use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub debug_log: bool,
    pub gamepad_index: i32,
    pub left_intensity: f64,
    pub right_intensity: f64,
    pub resistance_scale: f64,
    pub vibration_scale: f64,
    pub erm_floor: f64,
    pub curve_exponent: f64,
    pub weapon_pulse_ms: u32,
    pub bite_pulse_ms: u32,
    pub rest_deadzone: f64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            debug_log: false,
            gamepad_index: -1,
            left_intensity: 1.0,
            right_intensity: 1.0,
            resistance_scale: 0.90,
            vibration_scale: 1.0,
            erm_floor: 0.28,
            curve_exponent: 0.85,
            weapon_pulse_ms: 95,
            bite_pulse_ms: 55,
            rest_deadzone: 0.03,
        }
    }
}

pub const DEFAULT_INI: &str = "\
# Impulse VI Configuration
# Changes are reloaded automatically about once per second while playing.

[general]
# Master switch to enable or disable LT/RT Impulse Trigger output
enabled = true

# Write verbose effect transitions to impulse_vi.log (useful for diagnostics)
debug_log = false

# Scale for resistance-based DualSense effects (Feedback / Slope / Weapon), 0.0..=1.5
resistance_scale = 0.90

# Scale for vibrating DualSense effects (Vibration), 0.0..=1.5
vibration_scale = 1.00

[triggers]
# Controller selection in Windows.Gaming.Input (-1 = Auto, 0..=15 = specific controller index)
gamepad_index = -1

# Independent intensity multipliers for Left Trigger (LT) and Right Trigger (RT), 0.0..=1.5
left_intensity = 1.00
right_intensity = 1.00

[tuning]
# Minimum ERM motor drive floor (0.00..=0.60) so low DualSense strengths (1..2) still spin trigger motors
erm_floor = 0.28

# Response curve exponent (0.40..=2.00). Lower values boost light effects; higher values emphasize heavy walls
curve_exponent = 0.85

# Total duration in milliseconds of the crisp Weapon break kick (25..=200)
weapon_pulse_ms = 95

# Duration in milliseconds of the tactile bite when stepping into firmer resistance zones (15..=150)
bite_pulse_ms = 55

# Trigger pull deadzone (0.00..=0.20) below which faint baseline preload (strength 1) stays quiet at rest
rest_deadzone = 0.03
";

fn parse_bool(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_f64_clamped(val: &str, min: f64, max: f64) -> Option<f64> {
    let parsed: f64 = val.trim().parse().ok()?;
    if parsed.is_finite() {
        Some(parsed.clamp(min, max))
    } else {
        None
    }
}

fn parse_u32_clamped(val: &str, min: u32, max: u32) -> Option<u32> {
    let parsed: u32 = val.trim().parse().ok()?;
    Some(parsed.clamp(min, max))
}

fn parse_i32_clamped(val: &str, min: i32, max: i32) -> Option<i32> {
    let parsed: i32 = val.trim().parse().ok()?;
    Some(parsed.clamp(min, max))
}

pub fn parse_ini(text: &str) -> Config {
    let mut cfg = Config::default();
    let mut section = String::new();

    for raw_line in text.lines() {
        let line = raw_line.split(['#', ';']).next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();

        match (section.as_str(), key.as_str()) {
            ("general", "enabled") | ("", "enabled") => {
                if let Some(b) = parse_bool(val) {
                    cfg.enabled = b;
                }
            }
            ("general", "debug_log") | ("", "debug_log") => {
                if let Some(b) = parse_bool(val) {
                    cfg.debug_log = b;
                }
            }
            ("triggers", "gamepad_index") | ("general", "gamepad_index") | ("", "gamepad_index") => {
                if let Some(idx) = parse_i32_clamped(val, -1, 15) {
                    cfg.gamepad_index = idx;
                }
            }
            ("general", "resistance_scale") | ("", "resistance_scale") => {
                if let Some(f) = parse_f64_clamped(val, 0.0, 1.5) {
                    cfg.resistance_scale = f;
                }
            }
            ("general", "vibration_scale") | ("", "vibration_scale") => {
                if let Some(f) = parse_f64_clamped(val, 0.0, 1.5) {
                    cfg.vibration_scale = f;
                }
            }
            ("triggers", "left_intensity")
            | ("general", "left_intensity")
            | ("", "left_intensity") => {
                if let Some(f) = parse_f64_clamped(val, 0.0, 1.5) {
                    cfg.left_intensity = f;
                }
            }
            ("triggers", "right_intensity")
            | ("general", "right_intensity")
            | ("", "right_intensity") => {
                if let Some(f) = parse_f64_clamped(val, 0.0, 1.5) {
                    cfg.right_intensity = f;
                }
            }
            ("tuning", "erm_floor") | ("general", "erm_floor") | ("", "erm_floor") => {
                if let Some(f) = parse_f64_clamped(val, 0.0, 0.60) {
                    cfg.erm_floor = f;
                }
            }
            ("tuning", "curve_exponent")
            | ("general", "curve_exponent")
            | ("", "curve_exponent") => {
                if let Some(f) = parse_f64_clamped(val, 0.40, 2.00) {
                    cfg.curve_exponent = f;
                }
            }
            ("tuning", "weapon_pulse_ms")
            | ("general", "weapon_pulse_ms")
            | ("", "weapon_pulse_ms") => {
                if let Some(ms) = parse_u32_clamped(val, 25, 200) {
                    cfg.weapon_pulse_ms = ms;
                }
            }
            ("tuning", "bite_pulse_ms")
            | ("general", "bite_pulse_ms")
            | ("", "bite_pulse_ms") => {
                if let Some(ms) = parse_u32_clamped(val, 15, 150) {
                    cfg.bite_pulse_ms = ms;
                }
            }
            ("tuning", "rest_deadzone")
            | ("general", "rest_deadzone")
            | ("", "rest_deadzone") => {
                if let Some(f) = parse_f64_clamped(val, 0.0, 0.20) {
                    cfg.rest_deadzone = f;
                }
            }
            _ => {}
        }
    }

    cfg
}

pub fn load_or_create(path: &Path) -> Config {
    if !path.exists() {
        let _ = fs::write(path, DEFAULT_INI);
        return Config::default();
    }
    match fs::read_to_string(path) {
        Ok(text) => parse_ini(&text),
        Err(_) => Config::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_custom_config_values() {
        let ini = "
        [general]
        enabled = false
        debug_log = 1
        resistance_scale = 0.8
        vibration_scale = 0.5
        [triggers]
        gamepad_index = 2
        left_intensity = 1.25
        right_intensity = 0.3
        [tuning]
        erm_floor = 0.20
        curve_exponent = 1.10
        weapon_pulse_ms = 110
        bite_pulse_ms = 40
        rest_deadzone = 0.05
        ";
        let cfg = parse_ini(ini);
        assert!(!cfg.enabled);
        assert!(cfg.debug_log);
        assert_eq!(cfg.gamepad_index, 2);
        assert!((cfg.resistance_scale - 0.8).abs() < 1e-9);
        assert!((cfg.vibration_scale - 0.5).abs() < 1e-9);
        assert!((cfg.left_intensity - 1.25).abs() < 1e-9);
        assert!((cfg.right_intensity - 0.3).abs() < 1e-9);
        assert!((cfg.erm_floor - 0.20).abs() < 1e-9);
        assert!((cfg.curve_exponent - 1.10).abs() < 1e-9);
        assert_eq!(cfg.weapon_pulse_ms, 110);
        assert_eq!(cfg.bite_pulse_ms, 40);
        assert!((cfg.rest_deadzone - 0.05).abs() < 1e-9);
    }

    #[test]
    fn clamps_out_of_range_values() {
        let ini = "
        [triggers]
        gamepad_index = -99
        left_intensity = -5.0
        right_intensity = 9.0
        [tuning]
        erm_floor = 5.0
        curve_exponent = 0.1
        weapon_pulse_ms = 999
        bite_pulse_ms = 1
        rest_deadzone = 0.9
        ";
        let cfg = parse_ini(ini);
        assert_eq!(cfg.gamepad_index, -1);
        assert_eq!(cfg.left_intensity, 0.0);
        assert_eq!(cfg.right_intensity, 1.5);
        assert_eq!(cfg.erm_floor, 0.60);
        assert_eq!(cfg.curve_exponent, 0.40);
        assert_eq!(cfg.weapon_pulse_ms, 200);
        assert_eq!(cfg.bite_pulse_ms, 15);
        assert_eq!(cfg.rest_deadzone, 0.20);
    }
}
