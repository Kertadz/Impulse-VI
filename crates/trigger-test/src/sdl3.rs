use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const SDL_INIT_GAMEPAD: u32 = 0x0000_2000;
const SDL_PROP_GAMEPAD_CAP_TRIGGER_RUMBLE_BOOLEAN: &[u8] =
    b"SDL.joystick.cap.trigger_rumble\0";

#[repr(C)]
pub struct SdlGamepad {
    _private: [u8; 0],
}

type FnSdlInit = unsafe extern "C" fn(flags: u32) -> bool;
type FnSdlQuit = unsafe extern "C" fn();
type FnSdlGetError = unsafe extern "C" fn() -> *const c_char;
type FnSdlFree = unsafe extern "C" fn(mem: *mut c_void);
type FnSdlSetHint = unsafe extern "C" fn(name: *const c_char, value: *const c_char) -> bool;
type FnSdlUpdateGamepads = unsafe extern "C" fn();
type FnSdlGetGamepads = unsafe extern "C" fn(count: *mut c_int) -> *mut u32;
type FnSdlOpenGamepad = unsafe extern "C" fn(instance_id: u32) -> *mut SdlGamepad;
type FnSdlCloseGamepad = unsafe extern "C" fn(gamepad: *mut SdlGamepad);
type FnSdlGetGamepadName = unsafe extern "C" fn(gamepad: *mut SdlGamepad) -> *const c_char;
type FnSdlGetGamepadVendor = unsafe extern "C" fn(gamepad: *mut SdlGamepad) -> u16;
type FnSdlGetGamepadProduct = unsafe extern "C" fn(gamepad: *mut SdlGamepad) -> u16;
type FnSdlGetGamepadProperties = unsafe extern "C" fn(gamepad: *mut SdlGamepad) -> u32;
type FnSdlGetBooleanProperty =
    unsafe extern "C" fn(props: u32, name: *const c_char, default_value: bool) -> bool;
type FnSdlRumbleGamepadTriggers = unsafe extern "C" fn(
    gamepad: *mut SdlGamepad,
    left_rumble: u16,
    right_rumble: u16,
    duration_ms: u32,
) -> bool;

#[derive(Debug, Clone)]
pub struct SdlControllerInfo {
    pub instance_id: u32,
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub trigger_rumble_supported: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdlDriverProfile {
    Default,
    GameInput,
    Wgi,
}

impl SdlDriverProfile {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::GameInput => "gameinput (SDL_JOYSTICK_GAMEINPUT=1)",
            Self::Wgi => "wgi (SDL_JOYSTICK_WGI=1)",
        }
    }
}

pub struct Sdl3Api {
    module: HMODULE,
    loaded_from: String,
    init_called: bool,
    sdl_init: FnSdlInit,
    sdl_quit: FnSdlQuit,
    sdl_get_error: FnSdlGetError,
    sdl_free: FnSdlFree,
    sdl_set_hint: Option<FnSdlSetHint>,
    sdl_update_gamepads: FnSdlUpdateGamepads,
    sdl_get_gamepads: FnSdlGetGamepads,
    sdl_open_gamepad: FnSdlOpenGamepad,
    sdl_close_gamepad: FnSdlCloseGamepad,
    sdl_get_gamepad_name: FnSdlGetGamepadName,
    sdl_get_gamepad_vendor: FnSdlGetGamepadVendor,
    sdl_get_gamepad_product: FnSdlGetGamepadProduct,
    sdl_get_gamepad_properties: FnSdlGetGamepadProperties,
    sdl_get_boolean_property: FnSdlGetBooleanProperty,
    sdl_rumble_gamepad_triggers: FnSdlRumbleGamepadTriggers,
}

unsafe fn load_symbol<T: Copy>(module: HMODULE, name: &'static [u8]) -> Result<T, String> {
    debug_assert!(name.ends_with(&[0]));
    let proc = GetProcAddress(module, PCSTR(name.as_ptr()));
    let Some(addr) = proc else {
        let sym_name = CStr::from_bytes_with_nul(name)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "<invalid>".to_string());
        return Err(format!("Missing SDL3 symbol `{sym_name}`"));
    };
    Ok(std::mem::transmute_copy(&addr))
}

fn to_wide_null(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn candidate_sdl3_paths(explicit: Option<&Path>) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    if let Some(p) = explicit {
        out.push((p.to_path_buf(), p.display().to_string()));
        return out;
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("SDL3.dll");
            out.push((candidate.clone(), candidate.display().to_string()));
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        let candidate = cwd.join("SDL3.dll");
        if !out.iter().any(|(p, _)| p == &candidate) {
            out.push((candidate.clone(), candidate.display().to_string()));
        }
    }

    out.push((PathBuf::from("SDL3.dll"), "SDL3.dll (system / PATH)".to_string()));
    out
}

impl Sdl3Api {
    pub fn try_load(explicit_path: Option<&Path>) -> Result<Self, String> {
        let candidates = candidate_sdl3_paths(explicit_path);
        let mut errors = Vec::new();
        let mut loaded: Option<(HMODULE, String)> = None;

        for (path, label) in &candidates {
            if path.is_absolute() && !path.exists() {
                errors.push(format!("{label}: file not found"));
                continue;
            }
            let wide = to_wide_null(path);
            match unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) } {
                Ok(hmod) => {
                    loaded = Some((hmod, label.clone()));
                    break;
                }
                Err(e) => errors.push(format!("{label}: LoadLibraryW failed ({e})")),
            }
        }

        let Some((module, loaded_from)) = loaded else {
            return Err(format!("Could not load SDL3.dll ({})", errors.join("; ")));
        };

        let res = unsafe {
            Ok::<Self, String>(Self {
                module,
                loaded_from,
                init_called: false,
                sdl_init: load_symbol(module, b"SDL_Init\0")?,
                sdl_quit: load_symbol(module, b"SDL_Quit\0")?,
                sdl_get_error: load_symbol(module, b"SDL_GetError\0")?,
                sdl_free: load_symbol(module, b"SDL_free\0")?,
                sdl_set_hint: load_symbol(module, b"SDL_SetHint\0").ok(),
                sdl_update_gamepads: load_symbol(module, b"SDL_UpdateGamepads\0")?,
                sdl_get_gamepads: load_symbol(module, b"SDL_GetGamepads\0")?,
                sdl_open_gamepad: load_symbol(module, b"SDL_OpenGamepad\0")?,
                sdl_close_gamepad: load_symbol(module, b"SDL_CloseGamepad\0")?,
                sdl_get_gamepad_name: load_symbol(module, b"SDL_GetGamepadName\0")?,
                sdl_get_gamepad_vendor: load_symbol(module, b"SDL_GetGamepadVendor\0")?,
                sdl_get_gamepad_product: load_symbol(module, b"SDL_GetGamepadProduct\0")?,
                sdl_get_gamepad_properties: load_symbol(module, b"SDL_GetGamepadProperties\0")?,
                sdl_get_boolean_property: load_symbol(module, b"SDL_GetBooleanProperty\0")?,
                sdl_rumble_gamepad_triggers: load_symbol(
                    module,
                    b"SDL_RumbleGamepadTriggers\0",
                )?,
            })
        };

        let mut api = match res {
            Ok(v) => v,
            Err(e) => {
                unsafe {
                    let _ = FreeLibrary(module);
                }
                return Err(e);
            }
        };

        api.init_with_profile(SdlDriverProfile::Default)?;
        Ok(api)
    }

    pub fn set_hint(&self, name: &'static [u8], value: &'static [u8]) -> bool {
        let Some(f) = self.sdl_set_hint else {
            return false;
        };
        unsafe { f(name.as_ptr() as *const c_char, value.as_ptr() as *const c_char) }
    }

    pub fn init_with_profile(&mut self, profile: SdlDriverProfile) -> Result<(), String> {
        if self.init_called {
            unsafe {
                (self.sdl_quit)();
            }
            self.init_called = false;
        }

        match profile {
            SdlDriverProfile::Default => {
                let _ = self.set_hint(b"SDL_XINPUT_ENABLED\0", b"1\0");
                let _ = self.set_hint(b"SDL_JOYSTICK_WGI\0", b"0\0");
                let _ = self.set_hint(b"SDL_JOYSTICK_GAMEINPUT\0", b"0\0");
            }
            SdlDriverProfile::GameInput => {
                let _ = self.set_hint(b"SDL_XINPUT_ENABLED\0", b"0\0");
                let _ = self.set_hint(b"SDL_JOYSTICK_WGI\0", b"0\0");
                let _ = self.set_hint(b"SDL_JOYSTICK_GAMEINPUT\0", b"1\0");
            }
            SdlDriverProfile::Wgi => {
                let _ = self.set_hint(b"SDL_XINPUT_ENABLED\0", b"0\0");
                let _ = self.set_hint(b"SDL_JOYSTICK_GAMEINPUT\0", b"0\0");
                let _ = self.set_hint(b"SDL_JOYSTICK_WGI\0", b"1\0");
            }
        }

        let ok = unsafe { (self.sdl_init)(SDL_INIT_GAMEPAD) };
        if !ok {
            let err = self.last_error();
            return Err(format!(
                "SDL_Init(SDL_INIT_GAMEPAD) failed for {}: {err}",
                profile.label()
            ));
        }
        self.init_called = true;
        unsafe {
            (self.sdl_update_gamepads)();
        }
        Ok(())
    }

    pub fn loaded_from(&self) -> &str {
        &self.loaded_from
    }

    pub fn last_error(&self) -> String {
        unsafe {
            let ptr = (self.sdl_get_error)();
            if ptr.is_null() {
                "unknown SDL error".to_string()
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        }
    }

    pub fn list_controllers(&self) -> Result<Vec<SdlControllerInfo>, String> {
        unsafe {
            (self.sdl_update_gamepads)();
            let mut count: c_int = 0;
            let ids_ptr = (self.sdl_get_gamepads)(&mut count);
            if ids_ptr.is_null() {
                return Err(format!("SDL_GetGamepads failed: {}", self.last_error()));
            }

            let mut list = Vec::new();
            let count_usize = usize::try_from(count.max(0)).unwrap_or(0);
            let ids = std::slice::from_raw_parts(ids_ptr, count_usize);
            for &id in ids {
                if id == 0 {
                    continue;
                }
                let gp = (self.sdl_open_gamepad)(id);
                if gp.is_null() {
                    continue;
                }
                let name_ptr = (self.sdl_get_gamepad_name)(gp);
                let name = if name_ptr.is_null() {
                    format!("SDL Gamepad #{id}")
                } else {
                    CStr::from_ptr(name_ptr).to_string_lossy().into_owned()
                };
                let vendor_id = (self.sdl_get_gamepad_vendor)(gp);
                let product_id = (self.sdl_get_gamepad_product)(gp);
                let props = (self.sdl_get_gamepad_properties)(gp);
                let trigger_rumble_supported = if props != 0 {
                    (self.sdl_get_boolean_property)(
                        props,
                        SDL_PROP_GAMEPAD_CAP_TRIGGER_RUMBLE_BOOLEAN.as_ptr() as *const c_char,
                        false,
                    )
                } else {
                    false
                };
                (self.sdl_close_gamepad)(gp);

                list.push(SdlControllerInfo {
                    instance_id: id,
                    name,
                    vendor_id,
                    product_id,
                    trigger_rumble_supported,
                });
            }

            (self.sdl_free)(ids_ptr.cast());
            Ok(list)
        }
    }

    pub fn open_gamepad<'a>(&'a self, instance_id: u32) -> Result<SdlGamepadHandle<'a>, String> {
        let ptr = unsafe { (self.sdl_open_gamepad)(instance_id) };
        let Some(handle) = NonNull::new(ptr) else {
            return Err(format!(
                "SDL_OpenGamepad({instance_id}) failed: {}",
                self.last_error()
            ));
        };
        Ok(SdlGamepadHandle { api: self, handle })
    }
}

impl Drop for Sdl3Api {
    fn drop(&mut self) {
        unsafe {
            if self.init_called {
                (self.sdl_quit)();
            }
            let _ = FreeLibrary(self.module);
        }
    }
}

pub struct SdlGamepadHandle<'a> {
    api: &'a Sdl3Api,
    handle: NonNull<SdlGamepad>,
}

impl<'a> SdlGamepadHandle<'a> {
    pub fn rumble_triggers(&self, left: u16, right: u16, duration_ms: u32) -> Result<(), String> {
        let ok = unsafe {
            (self.api.sdl_rumble_gamepad_triggers)(self.handle.as_ptr(), left, right, duration_ms)
        };
        if !ok {
            return Err(format!(
                "SDL_RumbleGamepadTriggers({left}, {right}, {duration_ms}ms) failed: {}",
                self.api.last_error()
            ));
        }
        Ok(())
    }

    pub fn stop_triggers(&self) -> Result<(), String> {
        self.rumble_triggers(0, 0, 0)
    }
}

impl<'a> Drop for SdlGamepadHandle<'a> {
    fn drop(&mut self) {
        let _ = self.stop_triggers();
        unsafe {
            (self.api.sdl_close_gamepad)(self.handle.as_ptr());
        }
    }
}
