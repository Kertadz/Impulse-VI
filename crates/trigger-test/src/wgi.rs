use std::thread;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Gaming::Input::{Gamepad, GamepadVibration, RawGameController};
use windows::Win32::Foundation::{FreeLibrary, RPC_E_CHANGED_MODE};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

#[derive(Clone)]
pub struct WgiControllerInfo {
    pub index: usize,
    pub display_name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub gamepad: Gamepad,
}

pub struct WgiContext;

impl WgiContext {
    pub fn init() -> Result<Self, String> {
        let res = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        if let Err(err) = res {
            // RPC_E_CHANGED_MODE means COM/WinRT was already initialized with another apartment model,
            // which is still usable for Windows.Gaming.Input statics.
            if err.code() != RPC_E_CHANGED_MODE {
                return Err(format!("RoInitialize(RO_INIT_MULTITHREADED) failed: {err}"));
            }
        }
        Ok(Self)
    }

    pub fn list_controllers(&self) -> Result<Vec<WgiControllerInfo>, String> {
        // Windows.Gaming.Input enumerates devices asynchronously after first static access
        // in console applications without a WinRT dispatcher loop.
        let mut gamepads = Gamepad::Gamepads()
            .map_err(|e| format!("Gamepad::Gamepads() failed: {e}"))?;

        for _ in 0..20 {
            let count = gamepads
                .Size()
                .map_err(|e| format!("IVectorView::Size() failed: {e}"))?;
            if count > 0 {
                break;
            }
            thread::sleep(Duration::from_millis(50));
            gamepads = Gamepad::Gamepads()
                .map_err(|e| format!("Gamepad::Gamepads() failed: {e}"))?;
        }

        let count = gamepads
            .Size()
            .map_err(|e| format!("IVectorView::Size() failed: {e}"))?;
        let mut out = Vec::with_capacity(count as usize);

        for i in 0..count {
            let gamepad = gamepads
                .GetAt(i)
                .map_err(|e| format!("IVectorView::GetAt({i}) failed: {e}"))?;

            let (display_name, vendor_id, product_id) =
                match RawGameController::FromGameController(&gamepad) {
                    Ok(raw) => {
                        let name = raw
                            .DisplayName()
                            .map(|s| s.to_string_lossy())
                            .unwrap_or_else(|_| format!("WGI Gamepad #{}", i + 1));
                        let vid = raw.HardwareVendorId().unwrap_or(0);
                        let pid = raw.HardwareProductId().unwrap_or(0);
                        (name, vid, pid)
                    }
                    Err(_) => (format!("WGI Gamepad #{}", i + 1), 0, 0),
                };

            out.push(WgiControllerInfo {
                index: i as usize,
                display_name,
                vendor_id,
                product_id,
                gamepad,
            });
        }

        Ok(out)
    }
}

pub struct WgiGamepadGuard {
    gamepad: Gamepad,
}

impl WgiGamepadGuard {
    pub fn new(gamepad: Gamepad) -> Self {
        Self { gamepad }
    }

    pub fn set_triggers(&self, left: f64, right: f64) -> Result<(), String> {
        let vibration = GamepadVibration {
            LeftMotor: 0.0,
            RightMotor: 0.0,
            LeftTrigger: left.clamp(0.0, 1.0),
            RightTrigger: right.clamp(0.0, 1.0),
        };
        self.gamepad
            .SetVibration(vibration)
            .map_err(|e| format!("Gamepad::SetVibration({left:.2}, {right:.2}) failed: {e}"))
    }

    pub fn stop(&self) -> Result<(), String> {
        self.gamepad
            .SetVibration(GamepadVibration::default())
            .map_err(|e| format!("Gamepad::SetVibration(0) failed: {e}"))
    }
}

impl Drop for WgiGamepadGuard {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

pub fn check_gameinput_dll_available() -> bool {
    let wide: Vec<u16> = "GameInput.dll\0".encode_utf16().collect();
    match unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) } {
        Ok(hmod) => {
            unsafe {
                let _ = FreeLibrary(hmod);
            }
            true
        }
        Err(_) => false,
    }
}
