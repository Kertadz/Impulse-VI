mod config;
mod effects;
mod filter;
mod hooks;
mod logger;
mod port;
mod sdl;
mod storage;
#[cfg(test)]
mod virtual_test;
mod worker;

use std::ffi::c_void;
use std::thread;

use windows::core::BOOL;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows::Win32::System::SystemServices::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH};

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    hmodule: HMODULE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    match reason {
        DLL_PROCESS_ATTACH => {
            let _ = DisableThreadLibraryCalls(hmodule);
            let module_id = hmodule.0 as usize;
            // Lifetime is the game session. Never wait on a thread or mutex
            // from DllMain while the Windows loader lock is held.
            use windows::Win32::System::LibraryLoader::{
                GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                GET_MODULE_HANDLE_EX_FLAG_PIN,
            };
            let mut pinned = HMODULE::default();
            if GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                windows::core::PCWSTR(module_id as *const u16),
                &mut pinned,
            )
            .is_err()
            {
                return BOOL(0);
            }
            let started = thread::Builder::new()
                .name("impulse-vi-worker".to_string())
                .spawn(move || worker::run_worker(storage::ModsDir::locate(module_id)));
            BOOL(started.is_ok() as i32)
        }
        DLL_PROCESS_DETACH => {
            worker::request_shutdown();
            BOOL(1)
        }
        _ => BOOL(1),
    }
}
