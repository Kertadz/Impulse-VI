use crate::controller::{Controllers, TriggerOutput};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::Gaming::Input::Gamepad;

pub const PULSE: Duration = Duration::from_millis(1200);

// Three distinct peaks with a short rest between them. Strength comes from
// the two live sliders, including zero for a channel that is switched off.
fn sample(elapsed: Duration, levels: [f64; 2]) -> [f64; 2] {
    if elapsed >= PULSE || elapsed.as_millis() % 400 >= 300 {
        [0., 0.]
    } else {
        levels
    }
}

#[derive(Debug, PartialEq)]
enum Command {
    Count,
    Stop,
    Play {
        grips: bool,
        request: u32,
        index: u32,
        left: u16,
        right: u16,
    },
}

fn parse(message: &str) -> Option<Command> {
    match message {
        "pads" => return Some(Command::Count),
        "stop" => return Some(Command::Stop),
        _ => {}
    }
    let mut parts = message.split(':');
    let grips = match parts.next()? {
        "play" => false,
        "grips" => true,
        _ => return None,
    };
    let request = parts.next()?.parse().ok()?;
    let index = parts.next()?.parse().ok()?;
    let left = parts.next()?.parse().ok()?;
    let right = parts.next()?.parse().ok()?;
    if parts.next().is_some() || (left == 0 && right == 0) {
        return None;
    }
    Some(Command::Play {
        grips,
        request,
        index,
        left,
        right,
    })
}

// WGI carries four levels in one struct. Keep the grip levels intact on both
// the start and stop writes. Do not use grip rumble as a trigger fallback.
fn set(pad: &Gamepad, left: u16, right: u16, grips: bool) -> windows::core::Result<()> {
    let mut v = pad.Vibration()?;
    let [l, r] = [left, right].map(|n| f64::from(n) / 65535.);
    if grips {
        v.LeftMotor = l;
        v.RightMotor = r;
    } else {
        v.LeftTrigger = l;
        v.RightTrigger = r;
    }
    pad.SetVibration(v)
}

#[derive(PartialEq)]
enum Device {
    Sdl(u32),
    Windows(Gamepad),
}

struct Channel {
    grips: bool,
    device: Device,
    output: TriggerOutput,
    pulse: Option<(Instant, [f64; 2])>,
    position: Option<[u8; 2]>,
}

impl Channel {
    fn update(&mut self, sdl: Option<&Controllers>, levels: [f64; 2]) -> Option<[f64; 2]> {
        match &self.device {
            Device::Sdl(id) => sdl?.read(*id, &mut self.output, levels, self.grips).ok(),
            Device::Windows(pad) => {
                if self.pulse.is_some() {
                    let [lt, rt] = levels.map(|v| (v * f64::from(u16::MAX)).round() as u16);
                    set(pad, lt, rt, self.grips).ok()?;
                }
                let reading = pad.GetCurrentReading().ok()?;
                Some([reading.LeftTrigger, reading.RightTrigger])
            }
        }
    }
}

#[derive(Default)]
pub struct Preview {
    sdl: Option<Controllers>,
    channels: Vec<Channel>,
    selected: Option<usize>,
}

impl Preview {
    // SDL and WGI stay on one MTA thread, independent of WebView layout
    // and its STA message pump. Exiting the window closes the channel.
    pub fn run(
        &mut self,
        commands: Receiver<String>,
        events: Sender<String>,
        focused: impl Fn() -> bool,
    ) {
        loop {
            match commands.recv_timeout(Duration::from_millis(8)) {
                Ok(command) => {
                    if let Some(result) = self.receive(&command, focused()) {
                        if events.send(result).is_err() {
                            break;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            for event in self.tick(focused()) {
                if events.send(event).is_err() {
                    return;
                }
            }
        }
        self.stop();
    }

    pub fn init(&mut self) {
        self.sdl = Controllers::load();
    }

    pub fn stop(&mut self) {
        if let Some(pad) = self.selected.and_then(|i| self.channels.get_mut(i)) {
            if pad.pulse.is_some() {
                for _ in 0..2 {
                    if pad.update(self.sdl.as_ref(), [0., 0.]).is_some() {
                        break;
                    }
                }
                pad.pulse = None;
            }
        }
    }

    fn scan(&mut self) -> String {
        let (driver, devices): (_, Vec<Device>) = if let Some(api) = &mut self.sdl {
            api.refresh();
            (
                "SDL3",
                api.available()
                    .into_iter()
                    .take(64)
                    .map(Device::Sdl)
                    .collect(),
            )
        } else {
            let mut found = vec![];
            if let Ok(pads) = Gamepad::Gamepads() {
                for i in 0..pads.Size().unwrap_or(0) {
                    if let Ok(pad) = pads.GetAt(i) {
                        found.push(Device::Windows(pad));
                    }
                }
            }
            ("WGI", found)
        };
        if !self.channels.iter().map(|c| &c.device).eq(devices.iter()) {
            self.stop();
            self.selected = None;
            self.channels = devices
                .into_iter()
                .map(|device| Channel {
                    grips: false,
                    device,
                    output: TriggerOutput::default(),
                    pulse: None,
                    position: None,
                })
                .collect();
        }
        let meta = self
            .channels
            .iter()
            .map(|c| match &c.device {
                Device::Sdl(id) => self
                    .sdl
                    .as_ref()
                    .map(|s| s.description(*id))
                    .unwrap_or_default(),
                Device::Windows(pad) => {
                    let name = windows::Gaming::Input::RawGameController::FromGameController(pad)
                        .and_then(|d| d.DisplayName())
                        .map(|s| s.to_string_lossy())
                        .unwrap_or("Windows Gamepad".into());
                    format!("{};?;?", name.replace([':', '|', ';'], " "))
                }
            })
            .collect::<Vec<_>>()
            .join("|");
        let (port, legacy) = crate::controller::installation()
            .map(|(p, _, l)| (p.label(), l))
            .unwrap_or(("SDL3", false));
        format!(
            "pads:{}:{driver}:{meta}:{port}:{}",
            self.channels.len(),
            legacy as u8
        )
    }

    // Refresh the same short SDL leases as in the game. Each channel
    // reports changed input while the window has focus.
    pub fn tick(&mut self, focused: bool) -> Vec<String> {
        if !focused {
            self.stop();
            for pad in &mut self.channels {
                pad.position = None;
            }
            return vec![];
        }
        if self.selected.is_some_and(|i| {
            self.channels[i]
                .pulse
                .is_some_and(|(start, _)| start.elapsed() >= PULSE)
        }) {
            self.stop();
        }
        let mut readings = Vec::new();
        for (index, pad) in self.channels.iter_mut().enumerate() {
            let levels = pad
                .pulse
                .map(|(start, levels)| sample(start.elapsed(), levels))
                .unwrap_or_default();
            let Some([lt, rt]) = pad.update(self.sdl.as_ref(), levels) else {
                pad.position = None;
                if pad.pulse.is_some() {
                    self.stop();
                    return vec!["failure".into()];
                }
                continue;
            };
            let position = [lt, rt].map(|v| (v.clamp(0., 1.) * 100.).round() as u8);
            if pad.position.replace(position) != Some(position) {
                readings.push(format!("axes:{index}:{}:{}", position[0], position[1]));
            }
        }
        readings
    }

    pub fn receive(&mut self, text: &str, focused: bool) -> Option<String> {
        match parse(text)? {
            Command::Count => Some(self.scan()),
            Command::Stop => {
                self.stop();
                None
            }
            Command::Play {
                grips,
                request,
                index,
                left,
                right,
            } => {
                self.stop();
                let status = if !focused {
                    "focus"
                } else if let Some(pad) = self.channels.get_mut(index as usize) {
                    self.selected = Some(index as usize);
                    pad.grips = grips;
                    let levels = [left, right].map(|v| f64::from(v) / f64::from(u16::MAX));
                    pad.pulse = Some((Instant::now(), levels));
                    if pad.update(self.sdl.as_ref(), levels).is_some() {
                        "playing"
                    } else {
                        self.stop();
                        "failed"
                    }
                } else {
                    "missing"
                };
                Some(format!("result:{request}:{status}"))
            }
        }
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pulses_are_bounded_and_keep_channels_independent() {
        let levels = [0., 0.45];
        for t in [0, 290, 400, 880, 1099] {
            assert_eq!(sample(Duration::from_millis(t), levels), levels);
        }
        for t in [300, 399, 750, 1100, 1200, 1600] {
            assert_eq!(sample(Duration::from_millis(t), levels), [0., 0.]);
        }
    }

    #[test]
    fn preview_protocol_accepts_independent_trigger_channels() {
        assert_eq!(
            parse("play:9:0:65535:0"),
            Some(Command::Play {
                grips: false,
                request: 9,
                index: 0,
                left: 65535,
                right: 0
            })
        );
        assert_eq!(
            parse("play:4:1:0:18"),
            Some(Command::Play {
                grips: false,
                request: 4,
                index: 1,
                left: 0,
                right: 18
            })
        );
        assert_eq!(
            parse("play:5:1:50:70"),
            Some(Command::Play {
                grips: false,
                request: 5,
                index: 1,
                left: 50,
                right: 70
            })
        );
        assert_eq!(parse("stop"), Some(Command::Stop));
        assert_eq!(parse("pads"), Some(Command::Count));
        assert!(matches!(
            parse("grips:1:0:250:0"),
            Some(Command::Play {
                grips: true,
                right: 0,
                ..
            })
        ));
    }
    #[test]
    fn rejects_other_motors_invalid_values_and_unbounded_durations() {
        for m in [
            "play:1:0:2:3:4",
            "play:1:-1:1:1",
            "play:1:0:65536:0",
            "play:1:0:0:0",
            "play:1:0:NaN:9",
            "dual:1:0:4:1",
            "play:2:0:4",
        ] {
            assert!(parse(m).is_none());
        }
    }
}
