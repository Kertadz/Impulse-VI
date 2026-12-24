mod focus_window;
mod sdl3;
mod wgi;

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::BOOL;
use windows::Win32::System::Console::SetConsoleCtrlHandler;

use crate::focus_window::FocusWindow;
use crate::sdl3::{Sdl3Api, SdlControllerInfo, SdlDriverProfile};
use crate::wgi::{check_gameinput_dll_available, WgiContext, WgiControllerInfo};

static ABORT_REQUESTED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn console_ctrl_handler(_ctrl_type: u32) -> BOOL {
    ABORT_REQUESTED.store(true, Ordering::SeqCst);
    BOOL(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackendPreference {
    Auto,
    Sdl3,
    Wgi,
}

#[derive(Debug, Clone)]
struct CliOptions {
    backend: BackendPreference,
    sdl3_path: Option<PathBuf>,
    controller_index: Option<usize>,
    intensity: f64,
    duration_ms: u64,
    pause_ms: u64,
    list_only: bool,
    no_window: bool,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            backend: BackendPreference::Auto,
            sdl3_path: None,
            controller_index: None,
            intensity: 0.75,
            duration_ms: 900,
            pause_ms: 350,
            list_only: false,
            no_window: false,
        }
    }
}

fn print_help() {
    println!(
        "Impulse VI - Xbox Impulse Trigger Hardware Test (v{})\n\
         \n\
         USAGE:\n\
           impulse-vi-trigger-test.exe [OPTIONS]\n\
         \n\
         OPTIONS:\n\
           --backend <auto|sdl3|wgi>   Backend selection (default: auto: SDL3 -> Windows.Gaming.Input)\n\
           --sdl3 <PATH>               Explicit path to SDL3.dll (e.g. from VODKA folder)\n\
           --index <N>                 0-based controller index to skip interactive prompt\n\
           --intensity <0.0..=1.0>     Trigger vibration strength (default: 0.75)\n\
           --duration-ms <MS>          Duration of each test step in ms (default: 900)\n\
           --pause-ms <MS>             Pause between steps in ms (default: 350)\n\
           --no-window                 Do not create helper Win32 foreground focus window\n\
           --list                      List detected controllers and trigger support, then exit\n\
           -h, --help                  Show this help message\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn parse_args<I>(args: I) -> Result<Option<CliOptions>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut opts = CliOptions::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return Ok(None);
            }
            "--list" => opts.list_only = true,
            "--no-window" => opts.no_window = true,
            "--backend" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--backend requires a value (auto|sdl3|wgi)".to_string())?;
                opts.backend = match val.to_ascii_lowercase().as_str() {
                    "auto" => BackendPreference::Auto,
                    "sdl3" => BackendPreference::Sdl3,
                    "wgi" => BackendPreference::Wgi,
                    other => {
                        return Err(format!(
                            "Unsupported backend `{other}`; expected auto, sdl3, or wgi"
                        ))
                    }
                };
            }
            "--sdl3" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--sdl3 requires a file path to SDL3.dll".to_string())?;
                opts.sdl3_path = Some(PathBuf::from(val));
            }
            "--index" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--index requires a numeric controller index".to_string())?;
                let parsed: usize = val
                    .parse()
                    .map_err(|_| format!("Invalid --index `{val}`; expected integer >= 0"))?;
                opts.controller_index = Some(parsed);
            }
            "--intensity" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--intensity requires a float in 0.0..=1.0".to_string())?;
                let parsed: f64 = val
                    .parse()
                    .map_err(|_| format!("Invalid --intensity `{val}`; expected float"))?;
                if !(0.0..=1.0).contains(&parsed) {
                    return Err("--intensity must be between 0.0 and 1.0".to_string());
                }
                opts.intensity = parsed;
            }
            "--duration-ms" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--duration-ms requires milliseconds".to_string())?;
                let parsed: u64 = val
                    .parse()
                    .map_err(|_| format!("Invalid --duration-ms `{val}`"))?;
                if parsed == 0 {
                    return Err("--duration-ms must be > 0".to_string());
                }
                opts.duration_ms = parsed;
            }
            "--pause-ms" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--pause-ms requires milliseconds".to_string())?;
                let parsed: u64 = val
                    .parse()
                    .map_err(|_| format!("Invalid --pause-ms `{val}`"))?;
                opts.pause_ms = parsed;
            }
            other => return Err(format!("Unknown argument `{other}` (use --help)")),
        }
    }
    Ok(Some(opts))
}

fn normalized_to_u16(value: f64) -> u16 {
    (value.clamp(0.0, 1.0) * f64::from(u16::MAX)).round() as u16
}

fn choose_index(count: usize, preset: Option<usize>) -> Result<usize, String> {
    if count == 0 {
        return Err("No controllers available to select".to_string());
    }
    if let Some(idx) = preset {
        if idx < count {
            return Ok(idx);
        }
        return Err(format!(
            "Controller index {idx} is out of range (found {count} controller(s))"
        ));
    }
    if count == 1 {
        println!("[Select] Single controller detected; selecting [0] automatically.");
        return Ok(0);
    }

    loop {
        print!("Select controller index [0..{}]: ", count - 1);
        io::stdout().flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        let bytes = io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
        if bytes == 0 {
            return Err("EOF on stdin while selecting controller (pass --index N)".to_string());
        }
        match line.trim().parse::<usize>() {
            Ok(idx) if idx < count => return Ok(idx),
            _ => println!("Invalid selection. Enter a number from 0 to {}.", count - 1),
        }
    }
}

fn sleep_interruptible(duration: Duration, focus_win: Option<&FocusWindow>) -> bool {
    let start = Instant::now();
    while start.elapsed() < duration {
        if ABORT_REQUESTED.load(Ordering::SeqCst) {
            return false;
        }
        if let Some(win) = focus_win {
            win.pump_messages();
        }
        let remaining = duration.saturating_sub(start.elapsed());
        thread::sleep(remaining.min(Duration::from_millis(20)));
    }
    true
}

fn run_sdl3_sequence(
    api: &Sdl3Api,
    controllers: &[SdlControllerInfo],
    opts: &CliOptions,
    focus_win: Option<&FocusWindow>,
) -> Result<(), String> {
    let idx = choose_index(controllers.len(), opts.controller_index)?;
    let chosen = &controllers[idx];
    println!(
        "[SDL3] Selected [{}]: \"{}\" (VID={:04X}, PID={:04X}, trigger_rumble={})",
        idx,
        chosen.name,
        chosen.vendor_id,
        chosen.product_id,
        chosen.trigger_rumble_supported
    );

    if !chosen.trigger_rumble_supported {
        return Err(format!(
            "Selected controller \"{}\" reports SDL.joystick.cap.trigger_rumble = false",
            chosen.name
        ));
    }

    let handle = api.open_gamepad(chosen.instance_id)?;
    handle.stop_triggers()?;

    let val = normalized_to_u16(opts.intensity);
    let step_dur = Duration::from_millis(opts.duration_ms);
    let pause_dur = Duration::from_millis(opts.pause_ms);

    let stages = [
        ("Stage 1/3: LT ONLY (body motors OFF)", val, 0u16),
        ("Stage 2/3: RT ONLY (body motors OFF)", 0u16, val),
        ("Stage 3/3: LT + RT TOGETHER (body motors OFF)", val, val),
    ];

    println!();
    println!(
        "[SDL3] Starting trigger sequence (intensity={:.0}%, step={}ms, pause={}ms)...",
        opts.intensity * 100.0,
        opts.duration_ms,
        opts.pause_ms
    );

    for (i, (label, lt, rt)) in stages.iter().enumerate() {
        if ABORT_REQUESTED.load(Ordering::SeqCst) {
            handle.stop_triggers()?;
            return Err("Aborted by user (Ctrl+C)".to_string());
        }

        println!("-> {label} [LT={lt}, RT={rt}]");
        let stage_start = Instant::now();
        while stage_start.elapsed() < step_dur {
            if ABORT_REQUESTED.load(Ordering::SeqCst) {
                handle.stop_triggers()?;
                return Err("Aborted by user (Ctrl+C)".to_string());
            }
            let remaining_ms = step_dur
                .saturating_sub(stage_start.elapsed())
                .as_millis()
                .clamp(50, 250) as u32;
            handle.rumble_triggers(*lt, *rt, remaining_ms + 50)?;
            let slice = step_dur
                .saturating_sub(stage_start.elapsed())
                .min(Duration::from_millis(120));
            if !sleep_interruptible(slice, focus_win) {
                handle.stop_triggers()?;
                return Err("Aborted by user (Ctrl+C)".to_string());
            }
        }

        handle.stop_triggers()?;
        if i + 1 < stages.len() {
            println!("   Pause ({}ms)...", opts.pause_ms);
            if !sleep_interruptible(pause_dur, focus_win) {
                handle.stop_triggers()?;
                return Err("Aborted by user (Ctrl+C)".to_string());
            }
        }
    }

    handle.stop_triggers()?;
    println!("[SDL3] Test sequence complete; trigger vibration stopped.");
    Ok(())
}

fn run_wgi_sequence(
    controllers: &[WgiControllerInfo],
    opts: &CliOptions,
    focus_win: Option<&FocusWindow>,
) -> Result<(), String> {
    let idx = choose_index(controllers.len(), opts.controller_index)?;
    let chosen = &controllers[idx];
    println!(
        "[WGI] Selected [{}]: \"{}\" (VID={:04X}, PID={:04X})",
        chosen.index, chosen.display_name, chosen.vendor_id, chosen.product_id
    );
    if let Some(win) = focus_win {
        println!(
            "[WGI] Helper Win32 focus window active (is_foreground={})",
            win.is_foreground()
        );
    } else {
        println!(
            "[WGI] Note: No helper window (--no-window); Windows Terminal may block WGI rumble!"
        );
    }

    let guard = wgi::WgiGamepadGuard::new(chosen.gamepad.clone());
    guard.stop()?;

    let step_dur = Duration::from_millis(opts.duration_ms);
    let pause_dur = Duration::from_millis(opts.pause_ms);
    let lvl = opts.intensity;

    let stages = [
        ("Stage 1/3: LT ONLY (body motors=0.0)", lvl, 0.0),
        ("Stage 2/3: RT ONLY (body motors=0.0)", 0.0, lvl),
        ("Stage 3/3: LT + RT TOGETHER (body motors=0.0)", lvl, lvl),
    ];

    println!();
    println!(
        "[WGI] Starting trigger sequence (intensity={:.0}%, step={}ms, pause={}ms)...",
        opts.intensity * 100.0,
        opts.duration_ms,
        opts.pause_ms
    );

    for (i, (label, lt, rt)) in stages.iter().enumerate() {
        if ABORT_REQUESTED.load(Ordering::SeqCst) {
            guard.stop()?;
            return Err("Aborted by user (Ctrl+C)".to_string());
        }

        println!("-> {label} [LT={lt:.2}, RT={rt:.2}]");
        guard.set_triggers(*lt, *rt)?;
        if !sleep_interruptible(step_dur, focus_win) {
            guard.stop()?;
            return Err("Aborted by user (Ctrl+C)".to_string());
        }

        guard.stop()?;
        if i + 1 < stages.len() {
            println!("   Pause ({}ms)...", opts.pause_ms);
            if !sleep_interruptible(pause_dur, focus_win) {
                guard.stop()?;
                return Err("Aborted by user (Ctrl+C)".to_string());
            }
        }
    }

    guard.stop()?;
    println!("[WGI] Test sequence complete; trigger vibration stopped.");
    Ok(())
}

fn probe_sdl3_profiles(api: &mut Sdl3Api) -> Vec<SdlControllerInfo> {
    let profiles = [
        SdlDriverProfile::Default,
        SdlDriverProfile::GameInput,
        SdlDriverProfile::Wgi,
    ];

    let mut best_list = Vec::new();
    for (idx, profile) in profiles.iter().enumerate() {
        if idx > 0 {
            if let Err(e) = api.init_with_profile(*profile) {
                println!("[SDL3/{}] Init error: {e}", profile.label());
                continue;
            }
        }

        match api.list_controllers() {
            Ok(list) => {
                println!(
                    "[SDL3/{}] Detected {} gamepad(s):",
                    profile.label(),
                    list.len()
                );
                for (i, c) in list.iter().enumerate() {
                    println!(
                        "  [{i}] \"{}\" (ID={}, VID={:04X}, PID={:04X}, trigger_rumble={})",
                        c.name,
                        c.instance_id,
                        c.vendor_id,
                        c.product_id,
                        c.trigger_rumble_supported
                    );
                }
                let has_trigger = list.iter().any(|c| c.trigger_rumble_supported);
                if has_trigger {
                    return list;
                }
                if best_list.is_empty() && !list.is_empty() {
                    best_list = list;
                }
            }
            Err(e) => {
                println!("[SDL3/{}] Enumeration error: {e}", profile.label());
            }
        }
    }

    best_list
}

fn run() -> Result<(), String> {
    let Some(opts) = parse_args(std::env::args().skip(1))? else {
        return Ok(());
    };

    unsafe {
        let _ = SetConsoleCtrlHandler(Some(console_ctrl_handler), true);
    }

    println!("=== Impulse VI - Xbox Trigger Vibration Test ===");
    println!(
        "[Env] GameInput.dll available on system: {}",
        check_gameinput_dll_available()
    );

    // Create a Win32 foreground window owned by this process unless --list or --no-window.
    // Windows.Gaming.Input and GameInput suppress rumble when launched under Windows Terminal
    // because WindowsTerminal.exe owns the foreground HWND rather than the child console process.
    let focus_win = if !opts.list_only && !opts.no_window {
        match FocusWindow::create_and_focus() {
            Ok(w) => {
                println!(
                    "[Focus] Created helper Win32 window (is_foreground={})",
                    w.is_foreground()
                );
                Some(w)
            }
            Err(e) => {
                println!("[Focus] Warning: could not create helper window: {e}");
                None
            }
        }
    } else {
        None
    };

    let try_sdl3 = opts.backend == BackendPreference::Auto || opts.backend == BackendPreference::Sdl3;
    let try_wgi = opts.backend == BackendPreference::Auto || opts.backend == BackendPreference::Wgi;

    let mut sdl_controllers: Vec<SdlControllerInfo> = Vec::new();
    let mut sdl_api: Option<Sdl3Api> = None;

    if try_sdl3 {
        match Sdl3Api::try_load(opts.sdl3_path.as_deref()) {
            Ok(mut api) => {
                println!("[SDL3] Loaded from: {}", api.loaded_from());
                sdl_controllers = probe_sdl3_profiles(&mut api);
                sdl_api = Some(api);
            }
            Err(e) => {
                println!("[SDL3] Unavailable: {e}");
                if opts.backend == BackendPreference::Sdl3 {
                    return Err(e);
                }
            }
        }
    }

    let sdl_has_trigger_support = sdl_controllers.iter().any(|c| c.trigger_rumble_supported);

    if opts.list_only || !sdl_has_trigger_support || opts.backend == BackendPreference::Wgi {
        if try_wgi {
            let ctx = WgiContext::init()?;
            let wgi_list = ctx.list_controllers()?;
            println!("[WGI] Detected {} gamepad(s):", wgi_list.len());
            for c in &wgi_list {
                println!(
                    "  [{}] \"{}\" (VID={:04X}, PID={:04X})",
                    c.index, c.display_name, c.vendor_id, c.product_id
                );
            }

            if opts.list_only {
                return Ok(());
            }

            if opts.backend == BackendPreference::Sdl3 {
                return Err("No controller with SDL3 trigger_rumble support found".to_string());
            }

            if wgi_list.is_empty() {
                return Err(
                    "No controllers found via Windows.Gaming.Input. \
                     Ensure the Xbox controller is powered on and connected via USB, Xbox Wireless Adapter, or Bluetooth."
                        .to_string(),
                );
            }

            if sdl_has_trigger_support && opts.backend == BackendPreference::Auto {
                if let Some(api) = sdl_api.as_ref() {
                    return run_sdl3_sequence(api, &sdl_controllers, &opts, focus_win.as_ref());
                }
            }

            if !sdl_has_trigger_support && opts.backend == BackendPreference::Auto {
                println!(
                    "[Fallback] SDL3 unavailable or reported trigger_rumble=false; \
                     using Windows.Gaming.Input."
                );
            }

            return run_wgi_sequence(&wgi_list, &opts, focus_win.as_ref());
        }
    }

    if opts.list_only {
        return Ok(());
    }

    if let Some(api) = sdl_api.as_ref() {
        return run_sdl3_sequence(api, &sdl_controllers, &opts, focus_win.as_ref());
    }

    Err("No usable trigger rumble backend available".to_string())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("\n[ERROR] {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_to_u16_bounds() {
        assert_eq!(normalized_to_u16(-0.5), 0);
        assert_eq!(normalized_to_u16(0.0), 0);
        assert_eq!(normalized_to_u16(0.5), 32768);
        assert_eq!(normalized_to_u16(1.0), u16::MAX);
        assert_eq!(normalized_to_u16(1.5), u16::MAX);
    }

    #[test]
    fn parse_args_validates_options() {
        let parsed = parse_args(vec![
            "--backend".to_string(),
            "wgi".to_string(),
            "--index".to_string(),
            "1".to_string(),
            "--intensity".to_string(),
            "0.6".to_string(),
            "--duration-ms".to_string(),
            "500".to_string(),
            "--pause-ms".to_string(),
            "200".to_string(),
            "--no-window".to_string(),
        ])
        .expect("args should parse")
        .expect("not help");

        assert_eq!(parsed.backend, BackendPreference::Wgi);
        assert_eq!(parsed.controller_index, Some(1));
        assert!((parsed.intensity - 0.6).abs() < 1e-9);
        assert_eq!(parsed.duration_ms, 500);
        assert_eq!(parsed.pause_ms, 200);
        assert!(parsed.no_window);
    }

    #[test]
    fn parse_args_rejects_out_of_range_intensity() {
        let err = parse_args(vec!["--intensity".to_string(), "1.2".to_string()])
            .expect_err("intensity > 1.0 must fail");
        assert!(err.contains("between 0.0 and 1.0"));
    }

    #[test]
    fn choose_index_rejects_empty_or_oob() {
        assert!(choose_index(0, None).is_err());
        assert!(choose_index(2, Some(2)).is_err());
        assert_eq!(choose_index(1, None).unwrap(), 0);
        assert_eq!(choose_index(3, Some(2)).unwrap(), 2);
    }
}
