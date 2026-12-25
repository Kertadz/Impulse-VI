use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::config;
use crate::effects::{TriggerEffect, TriggerRuntime};
use crate::hooks;
use crate::logger;
use crate::sdl::{Output, Sdl};
use crate::storage::ModsDir;

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

pub fn request_shutdown() {
    SHUTDOWN.store(true, Ordering::SeqCst);
    hooks::wake_worker();
}

fn has_focus() -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
    }
    pid == std::process::id()
}

#[derive(Default)]
struct Triggers {
    left: TriggerRuntime,
    right: TriggerRuntime,
    output: Output,
}

impl Triggers {
    fn stop(&mut self, sdl: &Sdl, id: u32) {
        if self.output.active() {
            if let Err(err) = sdl.update(id, &mut self.output, |_| [0.0; 2]) {
                logger::warn(err);
            }
        }
        *self = Self::default();
    }
}

pub fn run_worker(dir: Option<ModsDir>) {
    let mut cfg = config::load_or_create(dir.as_ref());
    logger::configure(dir.as_ref(), cfg.debug_log);
    logger::always(&format!(
        "Impulse VI v{} starting",
        env!("CARGO_PKG_VERSION")
    ));

    // Configure SDL before waiting for the game image. By the time a trigger
    // effect arrives the host has already selected and opened its input driver.
    let mut api = None;
    if cfg.enabled && cfg.sdl_wgi {
        if let Some(dir) = &dir {
            match Sdl::prepare_wgi(&dir.host_sdl()) {
                Ok(sdl) => {
                    api = Some(sdl);
                    logger::always("SDL3 WGI driver requested before joystick initialization");
                }
                Err(err) => logger::warn(err),
            }
        }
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
                break;
            }
        }

        thread::sleep(Duration::from_millis(100));
    }

    let mut active = None;
    let mut triggers = Triggers::default();
    let mut next_scan = Instant::now();
    let mut last_cfg_reload = Instant::now();
    let mut last_tick = None;

    while !SHUTDOWN.load(Ordering::Acquire) {
        let now = Instant::now();
        if now.duration_since(last_cfg_reload) >= Duration::from_secs(1) {
            let next = config::load_or_create(dir.as_ref());
            if next.debug_log != cfg.debug_log {
                logger::configure(dir.as_ref(), next.debug_log);
            }
            if cfg.gamepad_index != next.gamepad_index || !next.enabled {
                if let (Some(sdl), Some(id)) = (&api, active.take()) {
                    triggers.stop(sdl, id);
                }
                next_scan = now;
                last_tick = None;
            }
            cfg = next;
            last_cfg_reload = now;
        }

        let effects = hooks::snapshot_effects();
        let running = cfg.enabled
            && (effects.left != TriggerEffect::Off || effects.right != TriggerEffect::Off)
            && has_focus();

        if !running {
            if last_tick.take().is_some() {
                if let (Some(sdl), Some(id)) = (&api, active) {
                    triggers.stop(sdl, id);
                }
            }
            hooks::wait_for_event(Duration::from_millis(60));
            continue;
        }

        if active.is_none() && now >= next_scan {
            next_scan = now + Duration::from_secs(1);
            if api.is_none() {
                api = Sdl::from_host();
                if api.is_none() {
                    logger::warn("Waiting for host SDL3 trigger support");
                }
            }
            if let Some(sdl) = &api {
                active = sdl.select(cfg.gamepad_index);
                if let Some(id) = active {
                    logger::always(&format!("SDL3 trigger output ready, gamepad ID {id}"));
                } else {
                    logger::info("Waiting for an open SDL gamepad with trigger rumble");
                }
            }
        }

        if let (Some(sdl), Some(id)) = (&api, active) {
            // A long idle wait must not consume the beginning of a new impulse.
            let dt = last_tick
                .replace(now)
                .map(|prev| now.duration_since(prev).as_secs_f64())
                .unwrap_or(0.004);
            triggers.left.sync_epoch(effects.left_epoch);
            triggers.right.sync_epoch(effects.right_epoch);
            let result = sdl.update(id, &mut triggers.output, |[lt, rt]| {
                [
                    triggers
                        .left
                        .evaluate(effects.left, lt, dt, cfg.left_intensity, &cfg),
                    triggers
                        .right
                        .evaluate(effects.right, rt, dt, cfg.right_intensity, &cfg),
                ]
            });
            if let Err(err) = result {
                logger::warn(err);
                triggers.stop(sdl, id);
                active = None;
                last_tick = None;
                next_scan = now + Duration::from_secs(1);
            }
        }
        hooks::wait_for_event(Duration::from_millis(if active.is_some() {
            4
        } else {
            100
        }));
    }

    if let (Some(sdl), Some(id)) = (&api, active) {
        triggers.stop(sdl, id);
    }
    hooks::uninstall_all();
    logger::always("Impulse VI shut down cleanly.");
    logger::configure(None, false);
}
