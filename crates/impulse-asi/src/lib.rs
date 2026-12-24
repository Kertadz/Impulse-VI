mod config;
mod effects;
mod hooks;
mod logger;
mod worker;

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread::{self, JoinHandle};

use windows::core::BOOL;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleFileNameW};
use windows::Win32::System::SystemServices::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH};

static WORKER_HANDLE: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

fn module_directory(hmodule: HMODULE) -> PathBuf {
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(Some(hmodule), &mut buf) } as usize;
    if len > 0 {
        let s = String::from_utf16_lossy(&buf[..len]);
        let p = PathBuf::from(s);
        if let Some(parent) = p.parent() {
            return parent.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    hmodule: HMODULE,
    reason: u32,
    reserved: *mut c_void,
) -> BOOL {
    match reason {
        DLL_PROCESS_ATTACH => {
            let _ = DisableThreadLibraryCalls(hmodule);
            let dir = module_directory(hmodule);
            if let Ok(handle) = thread::Builder::new()
                .name("impulse-vi-worker".to_string())
                .spawn(move || worker::run_worker(dir))
            {
                if let Ok(mut guard) = WORKER_HANDLE.lock() {
                    *guard = Some(handle);
                }
            }
            BOOL(1)
        }
        DLL_PROCESS_DETACH => {
            worker::request_shutdown();
            // Only join the worker thread on explicit FreeLibrary (reserved == NULL);
            // during process termination (reserved != NULL), joining under the loader lock can deadlock.
            if reserved.is_null() {
                if let Ok(mut guard) = WORKER_HANDLE.lock() {
                    if let Some(handle) = guard.take() {
                        let _ = handle.join();
                    }
                }
            }
            BOOL(1)
        }
        _ => BOOL(1),
    }
}
