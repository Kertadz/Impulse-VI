#![windows_subsystem = "windows"]

mod controller;
mod live;
#[allow(dead_code)]
#[path = "../../impulse-asi/src/port.rs"]
mod port;
mod profile;
mod triggers;

use std::{cell::RefCell, sync::mpsc};
use triggers::Preview;
use webview2_com::{
    take_pwstr, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, WebMessageReceivedEventHandler,
};
use windows::{
    core::{w, Interface, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::{
            LibraryLoader::GetModuleHandleW,
            WinRT::{RoInitialize, RoUninitialize, RO_INIT_SINGLETHREADED},
        },
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            WindowsAndMessaging::*,
        },
    },
};

const PAGE: &str = include_str!("configurator.html");
const TIMER: usize = 1;

thread_local! {
    static FRAME: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
    static PAD: RefCell<Option<mpsc::Sender<String>>> = const { RefCell::new(None) };
}

fn send(text: String) {
    PAD.with_borrow(|slot| {
        if let Some(sender) = slot {
            let _ = sender.send(text);
        }
    });
}

unsafe fn resize(hwnd: HWND, controller: &ICoreWebView2Controller) {
    let mut bounds = RECT::default();
    if GetClientRect(hwnd, &mut bounds).is_ok() {
        let _ = controller.SetBounds(bounds);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            let view = FRAME.with_borrow(Clone::clone);
            if let Some(view) = view {
                resize(hwnd, &view);
            }
        }
        WM_ACTIVATEAPP if w.0 == 0 => send("stop".into()),
        WM_CLOSE => {
            send("stop".into());
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    LRESULT(0)
}

fn create_view(hwnd: HWND) -> webview2_com::Result<ICoreWebView2Controller> {
    let exe =
        std::env::current_exe().map_err(|e| webview2_com::Error::CallbackError(e.to_string()))?;
    // Keep the private WebView profile next to the portable configurator.
    let profile = HSTRING::from(exe.with_file_name("Impulse-VI.WebView2").as_os_str());
    let (send, receive) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |callback| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &profile, None, &callback)
                .map_err(Into::into)
        }),
        Box::new(move |status, env| {
            status?;
            let _ = send.send(env);
            Ok(())
        }),
    )?;
    let env = receive
        .try_recv()
        .ok()
        .flatten()
        .ok_or(webview2_com::Error::TaskCanceled)?;
    let environment: ICoreWebView2Environment10 = env.cast()?;
    let (send, receive) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |callback| unsafe {
            let options = environment.CreateCoreWebView2ControllerOptions()?;
            options.SetIsInPrivateModeEnabled(true)?;
            environment
                .CreateCoreWebView2ControllerWithOptions(hwnd, &options, &callback)
                .map_err(Into::into)
        }),
        Box::new(move |status, controller| {
            status?;
            let _ = send.send(controller);
            Ok(())
        }),
    )?;
    receive
        .try_recv()
        .ok()
        .flatten()
        .ok_or(webview2_com::Error::TaskCanceled)
}

unsafe fn attach(hwnd: HWND, controller: &ICoreWebView2Controller) -> windows::core::Result<()> {
    let view = controller.CoreWebView2()?;
    let settings = view.Settings()?;
    settings.SetIsStatusBarEnabled(false)?;
    settings.SetAreDevToolsEnabled(false)?;
    settings.SetAreHostObjectsAllowed(false)?;
    settings.SetAreDefaultContextMenusEnabled(false)?;
    settings.SetIsWebMessageEnabled(true)?;

    // Only the embedded, offline document may talk to this process. Never load
    // a remote page with access to controller commands.
    let mut token = 0;
    // NavigateToString starts as a data URL, then commits as about:blank.
    let startup = std::cell::Cell::new(true);
    view.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut url = PWSTR::null();
                args.Uri(&mut url)?;
                let uri = take_pwstr(url);
                let embedded = startup.replace(false)
                    && (uri == "about:blank" || uri.starts_with("data:text/html;"));
                args.SetCancel(!embedded)?;
            }
            Ok(())
        })),
        &mut token,
    )?;
    view.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
            if let Some(args) = args {
                args.SetHandled(true)?;
            }
            Ok(())
        })),
        &mut token,
    )?;
    let profile = RefCell::new(
        std::env::current_exe()
            .ok()
            .and_then(|exe| profile::Profile::open(exe.parent()?)),
    );
    view.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |web, args| {
            let (Some(_web), Some(args)) = (web, args) else {
                return Ok(());
            };
            let mut source = PWSTR::null();
            args.Source(&mut source)?;
            if take_pwstr(source) != "about:blank" {
                return Ok(());
            }
            let mut data = PWSTR::null();
            args.TryGetWebMessageAsString(&mut data)?;
            let data = take_pwstr(data);
            if let Some(text) = data.strip_prefix("save:") {
                let result = match profile.borrow_mut().as_mut() {
                    Some(p) if GetForegroundWindow() == hwnd => match p.save(text) {
                        Ok(()) => "saved",
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => "modified",
                        Err(_) => "denied",
                    },
                    _ => "denied",
                };
                _web.PostWebMessageAsString(&HSTRING::from(format!("write:{result}")))?;
                return Ok(());
            }
            if data.len() > 64 {
                return Ok(());
            }
            match data.split_once(':') {
                Some((mode @ ("press" | "pulse"), options)) if GetForegroundWindow() == hwnd => {
                    live::launch(options, mode == "pulse")
                }
                _ if data == "pads" => send(data),
                _ if data == "profile" => {
                    if let Some(p) = profile.borrow().as_ref() {
                        _web.PostWebMessageAsString(&HSTRING::from(format!(
                            "profile:{}",
                            p.raw()
                        )))?;
                    }
                }
                _ => {}
            }
            Ok(())
        })),
        &mut token,
    )?;

    resize(hwnd, controller);
    controller.SetIsVisible(true)?;
    view.NavigateToString(&HSTRING::from(PAGE))?;
    Ok(())
}

unsafe fn run() -> webview2_com::Result<()> {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let class = w!("ImpulseVIConfiguratorWindow");
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: class,
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 {
        return Err(windows::core::Error::from_thread().into());
    }
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        class,
        w!("Impulse VI · LT / RT"),
        WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        1220,
        882,
        None,
        None,
        Some(instance),
        None,
    )?;
    let controller = create_view(hwnd)?;
    FRAME.with_borrow_mut(|c| *c = Some(controller.clone()));
    let (sender, commands) = mpsc::channel();
    let (responses, inbox) = mpsc::channel();
    PAD.with_borrow_mut(|slot| *slot = Some(sender));
    attach(hwnd, &controller)?;
    if SetTimer(Some(hwnd), TIMER, 16, None) == 0 {
        return Err(windows::core::Error::from_thread().into());
    }
    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    let _ = SetForegroundWindow(hwnd);
    let window_id = hwnd.0 as usize;
    let worker = std::thread::spawn(move || {
        let initialized =
            RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED).is_ok();
        {
            let mut pad = Preview::default();
            pad.init();
            pad.run(commands, responses, || {
                GetForegroundWindow().0 as usize == window_id
            });
        }
        if initialized {
            RoUninitialize();
        }
    });
    let view = controller.CoreWebView2()?;
    let mut message = MSG::default();
    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
        if message.message == WM_TIMER && message.hwnd == hwnd && message.wParam.0 == TIMER {
            for text in inbox.try_iter() {
                let _ = view.PostWebMessageAsString(&HSTRING::from(text));
            }
            continue;
        }
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    PAD.with_borrow_mut(|slot| *slot = None);
    let _ = worker.join();
    let _ = KillTimer(Some(hwnd), TIMER);
    FRAME.with_borrow_mut(|c| c.take());
    controller.Close()?;
    DestroyWindow(hwnd)?;
    Ok(())
}

fn main() {
    if let Some(arg) = std::env::args().nth(1) {
        if let Some((flag @ ("--press" | "--pulse"), data)) = arg.split_once('=') {
            live::test(data, flag == "--pulse");
            return;
        }
    }
    unsafe {
        let init = RoInitialize(RO_INIT_SINGLETHREADED);
        let ok = match init {
            Ok(()) => {
                let result = run();
                RoUninitialize();
                result
            }
            Err(e) => Err(e.into()),
        };
        if let Err(err) = ok {
            let message=HSTRING::from(format!(
                "Impulse VI: cannot open the configurator. Check Microsoft Edge WebView2 Runtime and write access to the app directory.\n\n{err}"
            ));
            MessageBoxW(None, &message, w!("Impulse VI"), MB_ICONERROR | MB_OK);
        }
    }
}
