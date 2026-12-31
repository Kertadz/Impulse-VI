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
use crate::{filter, port::Port};

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

pub fn request_shutdown() {
    SHUTDOWN.store(true, Ordering::SeqCst);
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
            for _ in 0..2 {
                if sdl.update(id, &mut self.output, |_| [0.0; 2]).is_ok() {
                    break;
                }
                logger::warn("Trigger stop refused, lease expires within 80 ms");
            }
        }
        filter::take_triggers(None);
        *self = Self::default();
    }
}

pub fn run_worker(dir: Option<ModsDir>) {
    let Some(location) = dir.as_ref() else { return };
    let port = Port::detect(&location.host);
    if port == Port::Native {
        return;
    }
    let mut cfg = config::load_or_create(dir.as_ref());
    // Continued Legacy reads this preference before creating its pad pipeline.
    // Preserve launcher overrides, including an explicit opt-out.
    if cfg.enabled && port == Port::Continued && std::env::var_os("LARP_DS_TRIGGERS").is_none() {
        std::env::set_var("LARP_DS_TRIGGERS", "1");
    }
    let mix = cfg.enabled && cfg.xbox_mix && port == Port::Vodka && hooks::stock_092();
    if mix {
        // Only the current game launch. Do this before SDL or any scanning.
        std::env::set_var("LARP_DS_HAPTICS", "0");
    }
    logger::configure(dir.as_ref(), cfg.debug_log);
    logger::always(&format!(
        "Impulse VI v{} starting",
        env!("CARGO_PKG_VERSION")
    ));
    logger::always(&format!("Port={} Xbox mix requested={mix}", port.label()));

    // Never infer a driver override from a legacy sdl_wgi key. The optional
    // preference is local to this game process and only runs before SDL input.
    let mut api = None;
    if cfg.enabled && cfg.prefer_wgi {
        if let Some(dir) = &dir {
            let result = if port == Port::Continued {
                Sdl::prepare_wgi_for_host(&dir.host_sdl(), true)
            } else {
                Sdl::prepare_wgi(&dir.host_sdl())
            };
            match result {
                Ok(sdl) => {
                    api = Some(sdl);
                    logger::always("Requested SDL3 WGI trigger compatibility for this launch");
                }
                Err(e) => logger::warn(e),
            }
        }
    }
    if cfg.enabled && api.is_none() {
        api = Sdl::from_host();
    }

    logger::info("Scanning for game_scarlett_master.exe...");

    // Wait until the game has initialized the controller pipeline.
    let mut game_base_opt: Option<usize> = None;
    let mut first_seen_at: Option<Instant> = None;
    let mut last_wait_log = Instant::now();

    let mut routing = filter::Routing::default();
    let mut last_attempt = None;
    let mut next_probe = Instant::now();
    let mut next_config = Instant::now() + Duration::from_secs(1);
    let mut last_device = None;
    let mut waiting_for_pad = false;
    while !SHUTDOWN.load(Ordering::Acquire) {
        if Instant::now() >= next_config {
            cfg = config::load_or_create(dir.as_ref());
            logger::configure(dir.as_ref(), cfg.debug_log);
            if cfg.enabled && api.is_none() {
                api = Sdl::from_host();
            }
            next_config = Instant::now() + Duration::from_secs(1);
        }
        if let Some(sdl) = api.as_mut().filter(|_| cfg.enabled) {
            let selected = sdl.select(cfg.gamepad_index);
            let body = selected.or_else(|| sdl.choose(cfg.gamepad_index, false));
            filter::select_grips(body, &cfg);
            if last_device != body {
                last_device = body;
                if let Some((name, t, g)) = body.and_then(|id| sdl.describe(id)) {
                    logger::always(&format!("Controller {name} triggers={t} grips={g}"));
                } else {
                    logger::info("Controller disconnected");
                }
            }
            let limited = cfg.grip_left < 1. || cfg.grip_right < 1. || cfg.grip_limit < 1.;
            if body.is_some()
                && (!routing.triggers || (limited && !routing.grips))
                && last_attempt.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(5))
            {
                routing.enable(sdl, limited);
                last_attempt = Some(Instant::now());
            }
        } else {
            filter::select_grips(None, &cfg);
        }
        // A disabled plugin, or a pad with only grip rumble, needs no hook.
        if !cfg.enabled
            || (!routing.triggers && !matches!(port, Port::Vodka | Port::Tequila | Port::Suspect))
            || api
                .as_ref()
                .and_then(|s| s.select(cfg.gamepad_index))
                .is_none()
        {
            if !waiting_for_pad && cfg.enabled {
                logger::info("Waiting for SDL3 trigger support or exclusive trigger routing");
            }
            waiting_for_pad = cfg.enabled;
            hooks::wait_for_event(Duration::from_secs(1));
            continue;
        }

        waiting_for_pad = false;
        if game_base_opt.is_none() && Instant::now() >= next_probe {
            next_probe = Instant::now() + Duration::from_secs(2);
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
                    hooks::wait_for_event(Duration::from_secs(2));
                    cfg = config::load_or_create(dir.as_ref());
                    game_base_opt = None;
                    first_seen_at = None;
                    continue;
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
            if let Some(sdl) = api.as_mut() {
                let limited = next.grip_left < 1. || next.grip_right < 1. || next.grip_limit < 1.;
                if next.enabled
                    && limited
                    && !routing.grips
                    && last_attempt.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(5))
                {
                    routing.enable(sdl, true);
                    last_attempt = Some(now);
                }
                let body = active
                    .filter(|id| sdl.describe(*id).is_some())
                    .or_else(|| sdl.select(next.gamepad_index))
                    .or_else(|| sdl.choose(next.gamepad_index, false));
                filter::select_grips(body, &next);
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
                    filter::select_grips(Some(id), &cfg);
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
                // Pass through native effects while the player's triggers are at rest.
                filter::take_triggers(
                    (lt > cfg.rest_deadzone || rt > cfg.rest_deadzone).then_some(id),
                );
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
