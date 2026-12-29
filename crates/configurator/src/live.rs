//! Use the foreground window from the standalone diagnostic. Keeping this
//! short session in its own process also keeps WebView out of the input loop.
#[path = "../../trigger-test/src/focus_window.rs"]
mod focus;
use crate::triggers::Preview;
use std::{
    process::Command,
    time::{Duration, Instant},
};
use windows::{
    core::{w, HSTRING},
    Win32::{
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
        UI::WindowsAndMessaging::*,
    },
};

struct Test {
    grips: bool,
    english: bool,
    index: usize,
    strength: [u16; 2],
}

fn options(text: &str) -> Option<Test> {
    let mut fields = text.split(':');
    let english = match fields.next()? {
        "ru" => false,
        "en" => true,
        _ => return None,
    };
    let index = fields.next()?.parse().ok()?;
    let strength = [fields.next()?.parse().ok()?, fields.next()?.parse().ok()?];
    let grips = match fields.next() {
        None => false,
        Some("grips") => true,
        _ => return None,
    };
    if fields.next().is_some()
        || index >= 64
        || strength == [0, 0]
        || (grips && strength[0] != 0 && strength[1] != 0)
    {
        return None;
    }
    Some(Test {
        grips,
        english,
        index,
        strength,
    })
}

pub fn launch(args: &str, auto: bool) {
    if options(args).is_none() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let mode = if auto { "pulse" } else { "press" };
        if let Err(e) = Command::new(exe).arg(format!("--{mode}={args}")).spawn() {
            unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(e.to_string()),
                    w!("Impulse VI"),
                    MB_ICONERROR,
                );
            }
        }
    }
}

pub fn test(args: &str, auto: bool) {
    let Some(test) = options(args) else { return };
    unsafe {
        if RoInitialize(RO_INIT_MULTITHREADED).is_err() {
            return;
        }
        let result = run(test, auto);
        RoUninitialize();
        if let Err(error) = result {
            MessageBoxW(None, &HSTRING::from(error), w!("Impulse VI"), MB_ICONERROR);
        }
    }
}

fn run(test: Test, auto: bool) -> Result<(), String> {
    let win = focus::FocusWindow::create_and_focus()?;
    let hwnd = win.handle();
    if !win.is_foreground() {
        return Ok(());
    }
    if test.grips && !auto {
        return Err("Invalid motor test".into());
    }
    let instruction = if test.grips {
        if test.english {
            "Grip test. Close to stop."
        } else {
            "Проверка ручки. Закрой окно для остановки."
        }
    } else if auto {
        if test.english {
            "Trigger test. Close this window to stop."
        } else {
            "Проверка курков. Закрой окно для остановки."
        }
    } else if test.english {
        "Release, then squeeze LT or RT. Close to stop."
    } else {
        "Отпусти и нажми LT или RT. Закрой окно для остановки."
    };
    let label = unsafe {
        SetWindowTextW(hwnd, w!("Impulse VI  ·  LT / RT")).map_err(|e| e.to_string())?;
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            &HSTRING::from(instruction),
            WS_VISIBLE | WS_CHILD,
            12,
            10,
            392,
            65,
            Some(hwnd),
            None,
            None,
            None,
        )
        .map_err(|e| e.to_string())?
    };
    let mut pad = Preview::default();
    pad.init();
    let mut prev = [false; 2];
    let mut position = [0, 0];
    let mut seen = false;
    let mut label_text = String::new();
    let start = Instant::now();
    let mut step = 0;
    let mut auto_start = None;
    let [lt, rt] = test.strength;
    let power = |v: u16| (u32::from(v) * 100 + 32767) / 65535;
    while start.elapsed() < Duration::from_secs(30) {
        win.pump_messages();
        if !win.is_foreground() {
            break;
        }
        if auto && auto_start.is_some_and(|t: Instant| t.elapsed() >= crate::triggers::PULSE) {
            break;
        }
        if auto && !seen && start.elapsed() > Duration::from_secs(3) {
            return Err(if test.english {
                "Check the controller connection."
            } else {
                "Проверь подключение геймпада."
            }
            .into());
        }
        if step % 100 == 0 {
            pad.receive("pads", true);
        }
        step += 1;
        for event in pad.tick(true) {
            if event == "failure" {
                return Err("LT / RT: SDL3 / WGI output failed".into());
            }
            if let Some(values) = event.strip_prefix(&format!("axes:{}:", test.index)) {
                let Some((l, r)) = values.split_once(':') else {
                    continue;
                };
                position = [
                    l.parse::<u8>().unwrap_or_default(),
                    r.parse::<u8>().unwrap_or_default(),
                ];
                let held = position.map(|v| v > 12);
                if !auto && seen && ((held[0] && !prev[0]) || (held[1] && !prev[1])) {
                    pulse(
                        &mut pad,
                        test.index,
                        false,
                        if held[0] { lt } else { 0 },
                        if held[1] { rt } else { 0 },
                    )?;
                }
                prev = held;
                seen = true;
            }
        }
        let remaining = 30u64.saturating_sub(start.elapsed().as_secs());
        if auto && seen && auto_start.is_none() && start.elapsed() >= Duration::from_millis(250) {
            pulse(&mut pad, test.index, test.grips, lt, rt)?;
            auto_start = Some(Instant::now());
        }
        let message = if test.grips && seen {
            format!(
                "{instruction}\r\n\r\nL  {}%               R  {}%",
                power(lt),
                power(rt)
            )
        } else if auto && seen {
            format!(
                "{instruction}\r\n\r\nLT  {}%               RT  {}%",
                power(lt),
                power(rt)
            )
        } else if seen {
            format!(
                "{instruction}\r\n\r\nLT  {}%      RT  {}%                       {remaining} s",
                position[0], position[1]
            )
        } else {
            format!("SDL3 / WGI · #{} · {remaining} s", test.index + 1)
        };
        if message != label_text {
            unsafe {
                let _ = SetWindowTextW(label, &HSTRING::from(&message));
            }
            label_text = message;
        }
        std::thread::sleep(Duration::from_millis(9));
    }
    pad.stop();
    Ok(())
}

fn pulse(
    pad: &mut Preview,
    index: usize,
    grips: bool,
    left: u16,
    right: u16,
) -> Result<(), String> {
    if left == 0 && right == 0 {
        return Ok(());
    }
    let action = if grips { "grips" } else { "play" };
    let cmd = format!("{action}:1:{index}:{left}:{right}");
    if pad.receive(&cmd, true).as_deref() != Some("result:1:playing") {
        return Err("LT / RT: SDL3 / WGI output failed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_inputs() {
        assert!(options("ru:0:0:800:grips").unwrap().grips);
        assert!(options("ru:0:1:800:grips").is_none());
        assert_eq!(options("ru:0:65535:0").unwrap().strength, [65535, 0]);
        assert_eq!(options("en:1:0:800").unwrap().index, 1);
        for msg in [
            "ru:0:0:0",
            "en:0:65536:1",
            "en:64:0:1",
            "bad:3:1:0",
            "ru:0:1:0:0",
        ] {
            assert!(options(msg).is_none());
        }
    }
}
