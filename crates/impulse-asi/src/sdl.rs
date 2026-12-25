//! Borrow the host's SDL3 gamepads. Only the trigger-specific output API is resolved.
use std::ffi::{c_char, c_void};
use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleExW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LOAD_LIBRARY_SEARCH_SYSTEM32,
};

type Pad = *mut c_void;
type Id = u32;
type Rumble = unsafe extern "C" fn(Pad, u16, u16, u32) -> bool;
const REFRESH: Duration = Duration::from_millis(32);
const LEASE_MS: u32 = 80;

struct Module(HMODULE);

impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

pub struct Sdl {
    _module: Module,
    lock: unsafe extern "C" fn(),
    unlock: unsafe extern "C" fn(),
    list: unsafe extern "C" fn(*mut i32) -> *mut Id,
    free: unsafe extern "C" fn(*mut c_void),
    lookup: unsafe extern "C" fn(Id) -> Pad,
    connected: unsafe extern "C" fn(Pad) -> bool,
    properties: unsafe extern "C" fn(Pad) -> u32,
    boolean: unsafe extern "C" fn(u32, *const c_char, bool) -> bool,
    axis: unsafe extern "C" fn(Pad, i32) -> i16,
    rumble: Rumble,
}

// A borrowed SDL_Gamepad must never survive an unlock: the host can close it.
struct Lock<'a>(&'a Sdl);

impl Drop for Lock<'_> {
    fn drop(&mut self) {
        unsafe { (self.0.unlock)() }
    }
}

impl Sdl {
    pub fn from_host() -> Option<Self> {
        unsafe {
            let mut handle = HMODULE::default();
            GetModuleHandleExW(0, windows::core::w!("SDL3.dll"), &mut handle).ok()?;
            Self::bind(Module(handle))
        }
    }

    /// VODKA loads native mods before it opens its SDL gamepads. Select WGI in
    /// that window so the host and this mod use the same four-channel driver.
    pub fn prepare_wgi(path: &Path) -> Result<Self, &'static str> {
        if !path.is_absolute() {
            return Err("Expected an absolute path to the host SDL3.dll");
        }
        let path = windows::core::HSTRING::from(path.as_os_str());
        let handle = unsafe {
            LoadLibraryExW(
                &path,
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .map_err(|_| "Could not load the host SDL3.dll")?;
        let api = Self::bind(Module(handle)).ok_or("Host SDL3 lacks a required gamepad API")?;
        unsafe {
            type WasInit = unsafe extern "C" fn(u32) -> u32;
            type Hint = unsafe extern "C" fn(*const c_char, *const c_char, i32) -> bool;
            let was_init: WasInit = std::mem::transmute(
                GetProcAddress(handle, windows::core::s!("SDL_WasInit"))
                    .ok_or("SDL_WasInit unavailable")?,
            );
            let set: Hint = std::mem::transmute(
                GetProcAddress(handle, windows::core::s!("SDL_SetHintWithPriority"))
                    .ok_or("SDL_SetHintWithPriority unavailable")?,
            );
            const JOYSTICK: u32 = 0x0200;
            const OVERRIDE: i32 = 2;
            if was_init(JOYSTICK) != 0 {
                return Err("Host SDL gamepads already initialized, keeping existing input driver");
            }
            if !set(c"SDL_JOYSTICK_WGI".as_ptr(), c"1".as_ptr(), OVERRIDE)
                || !set(c"SDL_JOYSTICK_GAMEINPUT".as_ptr(), c"0".as_ptr(), OVERRIDE)
                || !set(c"SDL_XINPUT_ENABLED".as_ptr(), c"0".as_ptr(), OVERRIDE)
            {
                return Err("SDL declined WGI hints");
            }
        }
        Ok(api)
    }

    fn bind(module: Module) -> Option<Self> {
        let handle = module.0;
        unsafe {
            macro_rules! symbol {
                ($name:literal, $ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(handle, windows::core::s!($name))?,
                    )
                };
            }
            Some(Self {
                _module: module,
                lock: symbol!("SDL_LockJoysticks", unsafe extern "C" fn()),
                unlock: symbol!("SDL_UnlockJoysticks", unsafe extern "C" fn()),
                list: symbol!("SDL_GetGamepads", unsafe extern "C" fn(*mut i32) -> *mut Id),
                free: symbol!("SDL_free", unsafe extern "C" fn(*mut c_void)),
                lookup: symbol!("SDL_GetGamepadFromID", unsafe extern "C" fn(Id) -> Pad),
                connected: symbol!("SDL_GamepadConnected", unsafe extern "C" fn(Pad) -> bool),
                properties: symbol!("SDL_GetGamepadProperties", unsafe extern "C" fn(Pad) -> u32),
                boolean: symbol!(
                    "SDL_GetBooleanProperty",
                    unsafe extern "C" fn(u32, *const c_char, bool) -> bool
                ),
                axis: symbol!("SDL_GetGamepadAxis", unsafe extern "C" fn(Pad, i32) -> i16),
                rumble: symbol!("SDL_RumbleGamepadTriggers", Rumble),
            })
        }
    }

    fn lock(&self) -> Lock<'_> {
        unsafe { (self.lock)() };
        Lock(self)
    }

    pub fn select(&self, index: i32) -> Option<Id> {
        let _lock = self.lock();
        unsafe {
            let mut count = 0;
            let ids = (self.list)(&mut count);
            if ids.is_null() {
                return None;
            }
            let mut best = None;
            for slot in 0..count {
                if index >= 0 && slot != index {
                    continue;
                }
                let id = *ids.add(slot as usize);
                let pad = (self.lookup)(id);
                if pad.is_null() || !(self.connected)(pad) {
                    continue;
                }
                let props = (self.properties)(pad);
                if props == 0
                    || !(self.boolean)(props, c"SDL.joystick.cap.trigger_rumble".as_ptr(), false)
                {
                    continue;
                }
                best.get_or_insert(id);
                if self.pulls(pad).iter().any(|&v| v > 0.02) {
                    best = Some(id);
                    break;
                }
            }
            (self.free)(ids.cast());
            best
        }
    }

    unsafe fn pulls(&self, pad: Pad) -> [f64; 2] {
        // SDL_GAMEPAD_AXIS_LEFT_TRIGGER and SDL_GAMEPAD_AXIS_RIGHT_TRIGGER.
        [4, 5].map(|axis| f64::from((self.axis)(pad, axis).max(0)) / f64::from(i16::MAX))
    }

    pub fn update(
        &self,
        id: Id,
        output: &mut Output,
        evaluate: impl FnOnce([f64; 2]) -> [f64; 2],
    ) -> Result<(), &'static str> {
        let _lock = self.lock();
        unsafe {
            let pad = (self.lookup)(id);
            if pad.is_null() || !(self.connected)(pad) {
                return Err("SDL gamepad disconnected");
            }
            let values = evaluate(self.pulls(pad));
            output.send(values, Instant::now(), |lt, rt, ms| {
                (self.rumble)(pad, lt, rt, ms)
            })
        }
    }
}

#[derive(Default)]
pub struct Output {
    last: [u16; 2],
    sent_at: Option<Instant>,
}

impl Output {
    pub fn active(&self) -> bool {
        self.last != [0, 0]
    }

    fn send(
        &mut self,
        values: [f64; 2],
        now: Instant,
        write: impl FnOnce(u16, u16, u32) -> bool,
    ) -> Result<(), &'static str> {
        let motors = values.map(|v| (v.clamp(0.0, 1.0) * f64::from(u16::MAX)).round() as u16);
        if motors == self.last
            && (!self.active()
                || self
                    .sent_at
                    .is_some_and(|t| now.duration_since(t) < REFRESH))
        {
            return Ok(());
        }
        // Bound every nonzero command even if the worker exits between frames.
        let duration = if motors == [0, 0] { 0 } else { LEASE_MS };
        if !write(motors[0], motors[1], duration) {
            return Err("SDL_RumbleGamepadTriggers failed");
        }
        self.last = motors;
        self.sent_at = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_channels_refresh_and_stop_once() {
        let mut output = Output::default();
        let now = Instant::now();
        let mut calls = Vec::new();
        let mut send = |ms, values| {
            output
                .send(values, now + Duration::from_millis(ms), |l, r, duration| {
                    calls.push((l, r, duration));
                    true
                })
                .unwrap();
        };
        send(0, [0.0; 2]);
        send(4, [0.5, 0.0]);
        send(8, [0.5, 0.0]);
        send(36, [0.5, 0.0]);
        send(40, [0.0, 1.1]);
        send(44, [0.0; 2]);
        send(48, [0.0; 2]);
        assert_eq!(
            calls,
            [
                (32768, 0, LEASE_MS),
                (32768, 0, LEASE_MS),
                (0, 65535, LEASE_MS),
                (0, 0, 0)
            ]
        );
    }

    #[test]
    fn failed_stop_can_be_retried() {
        let mut output = Output::default();
        let now = Instant::now();
        output.send([1.0; 2], now, |_, _, _| true).unwrap();
        assert!(output.send([0.0; 2], now, |_, _, _| false).is_err());
        assert!(output.active());
        output.send([0.0; 2], now, |_, _, _| true).unwrap();
        assert!(!output.active());
    }
}
