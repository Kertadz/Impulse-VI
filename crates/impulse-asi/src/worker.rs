use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Gaming::Input::{Gamepad, GamepadVibration, RawGameController};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

use crate::config::{self, Config};
use crate::effects::{TriggerEffect, TriggerRuntime};
use crate::hooks;
use crate::logger;

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

pub fn request_shutdown() {
    SHUTDOWN.store(true, Ordering::SeqCst);
    hooks::wake_worker();
}

fn find_best_wgi_gamepad() -> Option<(Gamepad, String, u16, u16)> {
    let gamepads = Gamepad::Gamepads().ok()?;
    let count = gamepads.Size().ok()?;
    let mut fallback: Option<(Gamepad, String, u16, u16)> = None;

    for i in 0..count {
        let Ok(gp) = gamepads.GetAt(i) else {
            continue;
        };
        let (name, vid, pid) = match RawGameController::FromGameController(&gp) {
            Ok(raw) => (
                raw.DisplayName()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_else(|_| format!("WGI Gamepad #{i}")),
                raw.HardwareVendorId().unwrap_or(0),
                raw.HardwareProductId().unwrap_or(0),
            ),
            Err(_) => (format!("WGI Gamepad #{i}"), 0, 0),
        };

        // Prefer non-Xbox-360 devices (Xbox One / Series / GIP controllers support Impulse Triggers).
        let lower = name.to_ascii_lowercase();
        let is_x360 = lower.contains("xbox 360") || lower.contains("360");
        if !is_x360 {
            return Some((gp, name, vid, pid));
        }
        if fallback.is_none() {
            fallback = Some((gp, name, vid, pid));
        }
    }

    fallback
}

fn stop_gamepad_triggers(gp: &Gamepad, preserve_body: bool) {
    let (body_l, body_r) = if preserve_body {
        hooks::snapshot_body_rumble()
    } else {
        (0.0, 0.0)
    };
    let _ = gp.SetVibration(GamepadVibration {
        LeftMotor: body_l,
        RightMotor: body_r,
        LeftTrigger: 0.0,
        RightTrigger: 0.0,
    });
}

pub fn run_worker(base_dir: PathBuf) {
    let ini_path = base_dir.join("impulse_vi.ini");
    let log_path = base_dir.join("impulse_vi.log");

    let mut cfg: Config = config::load_or_create(&ini_path);
    logger::init(log_path, cfg.debug_log);
    logger::always(&format!(
        "Impulse VI v{} starting (dir={})",
        env!("CARGO_PKG_VERSION"),
        base_dir.display()
    ));

    unsafe {
        if let Err(err) = RoInitialize(RO_INIT_MULTITHREADED) {
            if err.code() != RPC_E_CHANGED_MODE {
                logger::warn(&format!("RoInitialize failed: {err}"));
            }
        }
    }

    if let Err(e) = hooks::install_xinput_iat_hook() {
        logger::warn(&format!("Could not hook XInputSetState IAT: {e}"));
    }

    logger::info("Scanning for game_scarlett_master.exe...");

    // Wait for `game_scarlett_master.exe` to map and for VODKA's own pad-apply hook to settle.
    let mut game_base_opt: Option<usize> = None;
    let mut first_seen_at: Option<Instant> = None;
    let mut last_wait_log = Instant::now();

    while !SHUTDOWN.load(Ordering::Acquire) {
        if game_base_opt.is_none() {
            if let Some(base) = hooks::find_game_base() {
                logger::always(&format!("Located game_scarlett_master.exe @ 0x{base:X}"));
                game_base_opt = Some(base);
                first_seen_at = Some(Instant::now());
            } else if last_wait_log.elapsed() >= Duration::from_secs(3) {
                logger::info("Still waiting for game_scarlett_master.exe in process memory...");
                last_wait_log = Instant::now();
            }
        }

        if let Some(base) = game_base_opt {
            let vodka_ready = hooks::is_vodka_pad_hook_ready(base);
            let timed_out = first_seen_at
                .map(|t| t.elapsed() >= Duration::from_secs(5))
                .unwrap_or(false);
            if vodka_ready || timed_out {
                logger::info(&format!(
                    "Installing pad apply hook (vodka_ready={vodka_ready}, timed_out={timed_out})"
                ));
                if let Err(e) = hooks::install_pad_apply_hook(base) {
                    logger::warn(&format!("Failed to install pad apply hook: {e}"));
                }
                hooks::try_hook_sdl_xinput_iat();
                break;
            }
        }

        thread::sleep(Duration::from_millis(100));
    }

    let mut active_gamepad: Option<(Gamepad, String, u16, u16)> = None;
    let mut lt_rt = TriggerRuntime::default();
    let mut rt_rt = TriggerRuntime::default();
    let mut triggers_were_active = false;
    let mut last_cfg_reload = Instant::now();
    let mut last_pad_scan = Instant::now() - Duration::from_secs(10);
    let mut last_tick = Instant::now();

    while !SHUTDOWN.load(Ordering::Acquire) {
        let now = Instant::now();
        let dt_s = now.duration_since(last_tick).as_secs_f64().clamp(0.001, 0.1);
        last_tick = now;

        if now.duration_since(last_cfg_reload) >= Duration::from_secs(1) {
            cfg = config::load_or_create(&ini_path);
            logger::set_debug_enabled(cfg.debug_log);
            last_cfg_reload = now;
        }

        if active_gamepad.is_none() && now.duration_since(last_pad_scan) >= Duration::from_secs(1) {
            last_pad_scan = now;
            if let Some(found) = find_best_wgi_gamepad() {
                logger::always(&format!(
                    "WGI gamepad ready: \"{}\" (VID={:04X}, PID={:04X})",
                    found.1, found.2, found.3
                ));
                active_gamepad = Some(found);
            }
        }

        let effects = hooks::snapshot_effects();
        let has_effect = cfg.enabled
            && (effects.left != TriggerEffect::Off || effects.right != TriggerEffect::Off);

        let mut drop_active_pad = false;
        if let Some((ref gp, ref name, _, _)) = active_gamepad {
            lt_rt.sync_epoch(effects.left_epoch);
            rt_rt.sync_epoch(effects.right_epoch);
            if has_effect {
                match gp.GetCurrentReading() {
                    Ok(reading) => {
                        let lt_val = lt_rt.evaluate(
                            effects.left,
                            reading.LeftTrigger,
                            dt_s,
                            cfg.left_intensity,
                            &cfg,
                        );
                        let rt_val = rt_rt.evaluate(
                            effects.right,
                            reading.RightTrigger,
                            dt_s,
                            cfg.right_intensity,
                            &cfg,
                        );
                        let (body_l, body_r) = hooks::snapshot_body_rumble();

                        if lt_val > 0.0 || rt_val > 0.0 || triggers_were_active {
                            if let Err(e) = gp.SetVibration(GamepadVibration {
                                LeftMotor: body_l,
                                RightMotor: body_r,
                                LeftTrigger: lt_val,
                                RightTrigger: rt_val,
                            }) {
                                logger::warn(&format!(
                                    "WGI SetVibration failed on \"{name}\": {e}"
                                ));
                                drop_active_pad = true;
                                triggers_were_active = false;
                                lt_rt.reset();
                                rt_rt.reset();
                            } else {
                                triggers_were_active = lt_val > 0.0 || rt_val > 0.0;
                            }
                        }
                    }
                    Err(e) => {
                        logger::warn(&format!("Controller \"{name}\" disconnected/unreadable: {e}"));
                        stop_gamepad_triggers(gp, true);
                        drop_active_pad = true;
                        triggers_were_active = false;
                        lt_rt.reset();
                        rt_rt.reset();
                    }
                }
            } else if triggers_were_active {
                stop_gamepad_triggers(gp, true);
                triggers_were_active = false;
                lt_rt.reset();
                rt_rt.reset();
            }
        }
        if drop_active_pad {
            active_gamepad = None;
        }

        if has_effect {
            hooks::wait_for_event(Duration::from_millis(4));
        } else {
            hooks::wait_for_event(Duration::from_millis(120));
        }
    }

    if let Some((ref gp, _, _, _)) = active_gamepad {
        stop_gamepad_triggers(gp, false);
    }
    hooks::uninstall_all();
    logger::always("Impulse VI shut down cleanly.");
}
