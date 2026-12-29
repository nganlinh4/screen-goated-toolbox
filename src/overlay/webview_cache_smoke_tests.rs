//! Opt-in check of the actual WebView2 profile path and completion callback.
use std::sync::mpsc;
use std::time::{Duration, Instant};

use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::CreateCoreWebView2EnvironmentWithOptions,
};
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    WS_EX_NOACTIVATE, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

#[test]
#[ignore = "requires the desktop WebView2 runtime"]
fn isolated_webview_clears_disk_cache_and_completes_its_request() {
    assert!(super::can_clear("common"));
    let temp = crate::paths::TestTempDir::new("browser-profile-smoke");
    let folder = temp.join("common");
    std::fs::create_dir(&folder).unwrap();
    // A new, never-visible parent and a unique scratch profile. Do not open
    // the application or navigate to any site.
    {
        let _com = crate::com_scope::ComScope::enter_strict(COINIT_APARTMENTTHREADED).unwrap();
        unsafe {
            let hwnd = crate::overlay::shell_policy::create_window(
                WS_EX_NOACTIVATE,
                w!("Static"),
                w!(""),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let (tx, rx) = mpsc::channel();
            let path = HSTRING::from(folder.as_os_str());
            CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| {
                    CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &path, None, &handler)
                        .map_err(webview2_com::Error::WindowsError)
                }),
                Box::new(move |result, environment| {
                    result?;
                    tx.send(environment).unwrap();
                    Ok(())
                }),
            )
            .unwrap();
            let environment = rx.recv().unwrap().unwrap();
            let (tx, rx) = mpsc::channel();
            CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| {
                    environment
                        .CreateCoreWebView2Controller(hwnd, &handler)
                        .map_err(webview2_com::Error::WindowsError)
                }),
                Box::new(move |result, controller| {
                    result?;
                    tx.send(controller).unwrap();
                    Ok(())
                }),
            )
            .unwrap();
            let controller = rx.recv().unwrap().unwrap();
            let core = controller.CoreWebView2().unwrap();
            super::queue(&temp, "common").unwrap();
            super::dispatch(&core, &temp).unwrap();
            let start = Instant::now();
            let mut message = MSG::default();
            while super::pending(&folder) && start.elapsed() < Duration::from_secs(15) {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                std::thread::sleep(Duration::from_millis(8));
            }
            controller.Close().unwrap();
            drop(core);
            drop(controller);
            DestroyWindow(hwnd).unwrap();
        }
    }
    assert!(!folder.join(super::REQUEST).exists());
}
