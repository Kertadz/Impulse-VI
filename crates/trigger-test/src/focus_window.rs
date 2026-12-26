use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    PeekMessageW, RegisterClassW, SetForegroundWindow, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, MSG, PM_REMOVE, SW_SHOWNORMAL, WINDOW_EX_STYLE, WNDCLASSW, WS_CAPTION, WS_SYSMENU,
    WS_VISIBLE,
};

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub struct FocusWindow {
    hwnd: HWND,
}

impl FocusWindow {
    pub fn create_and_focus() -> Result<Self, String> {
        unsafe {
            let hmodule = GetModuleHandleW(PCWSTR::null())
                .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
            let hinstance = hmodule.into();
            let class_name = w!("ImpulseVITriggerTestFocusWindow");

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class_name,
                w!("Impulse VI Trigger Test (Keep Focused)"),
                WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                120,
                120,
                420,
                110,
                None,
                None,
                Some(hinstance),
                None,
            )
            .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
            let this = Self { hwnd };
            this.pump_messages();
            Ok(this)
        }
    }

    pub fn pump_messages(&self) {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                let _ = DispatchMessageW(&msg);
            }
        }
    }

    pub fn handle(&self) -> HWND {
        self.hwnd
    }

    pub fn is_foreground(&self) -> bool {
        unsafe { GetForegroundWindow() == self.handle() }
    }
}

impl Drop for FocusWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
