//! Run once per SDL3 version in a fresh test process. Never open physical pads.
use crate::{config::Config, filter, sdl::Sdl};
use std::{
    ffi::c_void,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

// SDL 3.2 virtual joystick ABI. https://wiki.libsdl.org/SDL3/SDL_VirtualJoystickDesc
#[repr(C)]
struct Virtual {
    size: u32,
    kind: u16,
    reserved: [u16; 3],
    axes: u16,
    buttons: u16,
    more: [u16; 6],
    button_mask: u32,
    axis_mask: u32,
    name: *const i8,
    unused: [usize; 5],
    grips: extern "C" fn(usize, u16, u16) -> bool,
    triggers: extern "C" fn(usize, u16, u16) -> bool,
    tail: [usize; 4],
}
static G: AtomicU32 = AtomicU32::new(0);
static T: AtomicU32 = AtomicU32::new(0);
extern "C" fn body(_: usize, l: u16, r: u16) -> bool {
    G.store(pack(l, r), SeqCst);
    true
}
extern "C" fn triggers(_: usize, l: u16, r: u16) -> bool {
    T.store(pack(l, r), SeqCst);
    true
}
fn pack(l: u16, r: u16) -> u32 {
    (l as u32) << 16 | r as u32
}

#[test]
#[ignore = "set IMPULSE_TEST_SDL to an absolute path to a trusted SDL3.dll"]
fn virtual_routing() {
    let path = std::env::var_os("IMPULSE_TEST_SDL").unwrap();
    let mut api = Sdl::prepare_wgi_for_host(std::path::Path::new(&path), true).unwrap();
    unsafe {
        let h = GetModuleHandleW(windows::core::w!("SDL3.dll")).unwrap();
        macro_rules! load {
            ($name:literal,$ty:ty) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                    GetProcAddress(h, windows::core::s!($name)).unwrap(),
                )
            };
        }
        let hint = load!(
            "SDL_GetHint",
            unsafe extern "C" fn(*const std::ffi::c_char) -> *const std::ffi::c_char
        );
        for (name, value) in [
            (c"SDL_JOYSTICK_WGI", c"1"),
            (c"SDL_JOYSTICK_DIRECTINPUT", c"0"),
        ] {
            let actual = hint(name.as_ptr());
            assert!(!actual.is_null());
            assert_eq!(std::ffi::CStr::from_ptr(actual), value);
        }
        let init = load!("SDL_Init", unsafe extern "C" fn(u32) -> bool);
        let attach = load!(
            "SDL_AttachVirtualJoystick",
            unsafe extern "C" fn(*const Virtual) -> u32
        );
        let open = load!("SDL_OpenGamepad", unsafe extern "C" fn(u32) -> *mut c_void);
        let close = load!("SDL_CloseGamepad", unsafe extern "C" fn(*mut c_void));
        let detach = load!(
            "SDL_DetachVirtualJoystick",
            unsafe extern "C" fn(u32) -> bool
        );
        let update = load!("SDL_UpdateGamepads", unsafe extern "C" fn());
        let quit = load!("SDL_Quit", unsafe extern "C" fn());
        assert!(init(0x2000));
        let desc = Virtual {
            size: std::mem::size_of::<Virtual>() as u32,
            kind: 1,
            reserved: [0; 3],
            axes: 6,
            buttons: 15,
            more: [0; 6],
            button_mask: 0,
            axis_mask: 0,
            name: c"Impulse Test".as_ptr(),
            unused: [0; 5],
            grips: body,
            triggers,
            tail: [0; 4],
        };
        let id = attach(&desc);
        assert_ne!(id, 0);
        let pad = open(id);
        assert!(!pad.is_null());
        let (name, t, g) = api.describe(id).unwrap();
        assert!(t && g, "{name}: LT/RT={t} grips={g}");
        let mut route = filter::Routing::default();
        let native_trigger = api.rumble;
        route.enable(&mut api, true);
        assert!(route.grips && route.triggers, "SDL routing failed");
        let cfg = Config {
            grip_left: 0.,
            grip_right: 0.5,
            grip_limit: 0.25,
            ..Config::default()
        };
        filter::select_grips(Some(id), &cfg);
        assert!((api.grips)(pad, 45000, 60000, 60));
        assert_eq!(G.load(SeqCst), pack(0, 16384));
        assert!(native_trigger(pad, 100, 0, 80));
        assert_eq!(T.load(SeqCst), pack(100, 0));
        filter::take_triggers(Some(id));
        assert!((api.rumble)(pad, 0, 32555, 80));
        assert!(native_trigger(pad, 5555, 5555, 1000));
        assert_eq!(T.load(SeqCst), pack(0, 32555));
        filter::select_grips(
            Some(id),
            &Config {
                grip_limit: 0.,
                ..cfg
            },
        );
        assert!((api.grips)(pad, 60000, 65000, 500));
        assert_eq!(G.load(SeqCst), 0);
        assert_eq!(T.load(SeqCst), pack(0, 32555));
        std::thread::sleep(std::time::Duration::from_millis(120));
        update();
        assert_eq!(T.load(SeqCst), 0);
        filter::take_triggers(None);
        assert!(native_trigger(pad, 5, 6, 100));
        assert_eq!(T.load(SeqCst), pack(5, 6));
        close(pad);
        assert!(detach(id));
        assert!(api.describe(id).is_none());
        let fresh = attach(&desc);
        assert_ne!(id, fresh);
        let pad = open(fresh);
        assert!((api.grips)(pad, 123, 456, 35));
        assert_eq!(G.load(SeqCst), pack(123, 456));
        close(pad);
        assert!(detach(fresh));
        quit();
        // The test process exits with these process-lifetime callbacks installed.
        std::mem::forget(api);
    }
}
