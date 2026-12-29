//! Use the same driver, capability checks and trigger-only output as the ASI.
//! The configurator owns its SDL instance and must open and update its own pads.
#[allow(dead_code)] // The in-game loader also supports borrowing an initialized host.
#[path = "../../impulse-asi/src/sdl.rs"]
mod sdl;

use sdl::{Output, Sdl};
use std::ffi::c_void;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

type Pad = *mut c_void;

pub struct Controllers {
    api: Sdl,
    devices: Vec<(u32, Pad)>,
    list: unsafe extern "C" fn(*mut i32) -> *mut u32,
    free: unsafe extern "C" fn(*mut c_void),
    open: unsafe extern "C" fn(u32) -> Pad,
    close: unsafe extern "C" fn(Pad),
    update: unsafe extern "C" fn(),
    quit: unsafe extern "C" fn(),
}

pub fn installation() -> Option<(crate::port::Port, std::path::PathBuf, bool)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let root = if dir.file_name()?.eq_ignore_ascii_case("mods") {
        dir.parent()?
    } else {
        dir
    };
    let (port, dll) = crate::port::installed(root);
    Some((port, dll, dir.join("xbox-grips-092.asi").is_file()))
}

impl Controllers {
    pub fn load() -> Option<Self> {
        let (_, dll, _) = installation()?;
        let api = Sdl::prepare_wgi(&dll).ok()?;
        unsafe {
            let module = GetModuleHandleW(windows::core::w!("SDL3.dll")).ok()?;
            macro_rules! bind {
                ($name:literal,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(module, windows::core::s!($name))?,
                    )
                };
            }
            let init = bind!("SDL_Init", unsafe extern "C" fn(u32) -> bool);
            let result = Self {
                api,
                devices: Vec::new(),
                list: bind!(
                    "SDL_GetGamepads",
                    unsafe extern "C" fn(*mut i32) -> *mut u32
                ),
                free: bind!("SDL_free", unsafe extern "C" fn(*mut c_void)),
                open: bind!("SDL_OpenGamepad", unsafe extern "C" fn(u32) -> Pad),
                close: bind!("SDL_CloseGamepad", unsafe extern "C" fn(Pad)),
                update: bind!("SDL_UpdateGamepads", unsafe extern "C" fn()),
                quit: bind!("SDL_Quit", unsafe extern "C" fn()),
            };
            const GAMEPAD: u32 = 0x2000;
            init(GAMEPAD).then_some(result)
        }
    }

    pub fn refresh(&mut self) {
        unsafe {
            (self.update)();
            let mut count = 0;
            let ptr = (self.list)(&mut count);
            if ptr.is_null() {
                return;
            }
            let ids = std::slice::from_raw_parts(ptr, count.max(0) as usize);
            self.devices.retain(|&(id, pad)| {
                if ids.contains(&id) {
                    return true;
                }
                (self.close)(pad);
                false
            });
            for &id in ids {
                if self.devices.iter().any(|d| d.0 == id) {
                    continue;
                }
                let pad = (self.open)(id);
                if !pad.is_null() {
                    self.devices.push((id, pad));
                }
            }
            (self.free)(ptr.cast());
        }
    }

    pub fn available(&self) -> Vec<u32> {
        self.devices
            .iter()
            .filter_map(|(id, _)| self.api.describe(*id).map(|_| *id))
            .collect()
    }

    pub fn description(&self, id: u32) -> String {
        self.api
            .describe(id)
            .map(|(name, t, g)| format!("{name};{};{}", t as u8, g as u8))
            .unwrap_or_default()
    }

    pub fn read(
        &self,
        id: u32,
        output: &mut Output,
        levels: [f64; 2],
        grips: bool,
    ) -> Result<[f64; 2], &'static str> {
        unsafe { (self.update)() };
        let mut position = [0.; 2];
        self.api.write_pair(
            id,
            output,
            |pull| {
                position = pull;
                levels
            },
            if grips {
                self.api.grips
            } else {
                self.api.rumble
            },
        )?;
        Ok(position)
    }
}
impl Drop for Controllers {
    fn drop(&mut self) {
        unsafe {
            for (_, pad) in self.devices.drain(..) {
                (self.close)(pad);
            }
            (self.quit)();
        }
    }
}

pub use sdl::Output as TriggerOutput;
