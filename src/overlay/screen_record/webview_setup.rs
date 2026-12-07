// WebView creation and window initialization for the screen record window.

use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;
#[cfg(windows)]
use wry::WebViewBuilderExtWindows;
use wry::{Rect, WebViewBuilder};

use crate::win_types::SendHwnd;

use super::window_proc::sr_wnd_proc;
use super::{
    HwndWrapper, IpcRequest, PRE_FULLSCREEN_RECT, REGISTER_SR_CLASS, SERVER_PORT, SR_HWND,
    SR_WEB_CONTEXT, SR_WEBVIEW, embedded_assets, ipc, try_read_downloaded_bg,
    try_read_runtime_cursor_svg, wnd_http_response,
};

use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};

use super::handle_ipc_command;

const MAX_IPC_JSON_BYTES: usize = 128 * 1024 * 1024;
const MAX_CONCURRENT_IPC_JOBS: usize = 16;
const WEBVIEW_DISK_CACHE_BYTES: usize = 32 * 1024 * 1024;
const WEBVIEW_MEDIA_CACHE_BYTES: usize = 16 * 1024 * 1024;
static IPC_JOBS_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

struct IpcJobGuard;

impl Drop for IpcJobGuard {
    fn drop(&mut self) {
        IPC_JOBS_IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
    }
}

fn post_ipc_reply(
    target_hwnd_val: isize,
    id: String,
    result: Result<serde_json::Value, super::failure_cause::IpcRejection>,
) {
    let json_res = match result {
        Ok(res) => serde_json::json!({ "id": id, "result": res }),
        Err(err) => serde_json::json!({ "id": id, "error": err.to_json() }),
    };
    let script = format!(
        "window.dispatchEvent(new CustomEvent('ipc-reply', {{ detail: {} }}))",
        json_res
    );
    let script_ptr = Box::into_raw(Box::new(script));
    if unsafe {
        PostMessageW(
            Some(HWND(target_hwnd_val as *mut std::ffi::c_void)),
            super::WM_APP_RUN_SCRIPT,
            WPARAM(0),
            LPARAM(script_ptr as isize),
        )
    }
    .is_err()
    {
        unsafe {
            drop(Box::from_raw(script_ptr));
        }
    }
}

struct ComApartmentGuard {
    initialized: bool,
}

impl Drop for ComApartmentGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

pub(super) unsafe fn internal_create_sr_loop() {
    unsafe {
        crate::log_info!("[ScreenRecord] WebView thread started");
        let coinit_result = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _com_guard = ComApartmentGuard {
            initialized: coinit_result.is_ok(),
        };
        if coinit_result.is_ok() {
            crate::log_info!("[ScreenRecord] COM initialized as STA");
        } else {
            crate::log_info!(
                "[ScreenRecord] COM STA init failed: HRESULT 0x{:08X}",
                coinit_result.0 as u32
            );
        }

        let instance = GetModuleHandleW(None).unwrap();
        let class_name = windows::core::w!("ScreenRecord_Class");

        REGISTER_SR_CLASS.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(sr_wnd_proc),
                hInstance: instance.into(),
                lpszClassName: class_name,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                hbrBackground: CreateSolidBrush(COLORREF(0x00111111)),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let area = crate::overlay::display_placement::primary_work_area();
        let (width, height) = {
            let app = crate::APP.lock().unwrap();
            let (w, h) = app.config.screen_record_window_size;
            (w.max(800), h.max(500))
        };
        let rect = area.centered(width, height);

        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name,
            windows::core::w!("SGT Record"),
            WS_POPUP
                | WS_THICKFRAME
                | WS_CAPTION
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_CLIPCHILDREN,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .unwrap();

        SR_HWND = SendHwnd(hwnd);

        let corner_pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const std::ffi::c_void,
            std::mem::size_of_val(&corner_pref) as u32,
        );

        let wrapper = HwndWrapper(hwnd);

        SR_WEB_CONTEXT.with(|ctx| {
            if ctx.borrow().is_none() {
                let data_dir = std::env::var("SGT_SCREEN_RECORD_WEBVIEW2_DATA_DIR")
                    .ok()
                    .filter(|value| !value.trim().is_empty())
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| {
                        crate::overlay::webview_runtime::data_dir(
                            crate::overlay::webview_runtime::Profile::Recorder,
                        )
                    });
                crate::log_info!("[ScreenRecord] WebView data dir: {}", data_dir.display());
                *ctx.borrow_mut() = Some(crate::overlay::webview_runtime::create_context_at(
                    crate::overlay::webview_runtime::Profile::Recorder,
                    data_dir,
                ));
            }
        });

        let font_style_tag = format!(
            "<style id=\"sgt-font-face\">{}</style>",
            crate::overlay::html_components::font_manager::get_font_css()
        );

        // Read initial theme/lang from config
        let (init_lang, init_theme_mode, init_project_limit, init_upload_limit) = {
            let app = crate::APP.lock().unwrap();
            (
                app.config.ui_language.clone(),
                app.config.theme_mode.clone(),
                app.config.max_screen_record_projects.clamp(10, 100),
                app.config.max_screen_record_recent_uploads.clamp(4, 24),
            )
        };
        let init_theme = init_theme_mode.as_web_str();
        let webview_background_rgba = if init_theme == "dark" {
            (9, 9, 11, 255)
        } else {
            (250, 250, 250, 255)
        };
        let themed_html_root = if init_theme == "dark" {
            "<html lang=\"en\" class=\"dark\" data-sr-initial-theme=\"dark\">"
        } else {
            "<html lang=\"en\" data-sr-initial-theme=\"light\">"
        };

        // Set window icon based on initial theme
        crate::gui::utils::set_window_icon(hwnd, init_theme == "dark");

        let test_harness_init = if std::env::var("SGT_SCREEN_RECORD_TEST_HARNESS")
            .ok()
            .as_deref()
            == Some("1")
        {
            "try { window.history.replaceState(null, '', '/index.html?sgtTestHarness=1'); } catch (_) {}"
        } else {
            ""
        };
        let init_script = format!(
            r#"
        (function() {{
            const originalPostMessage = window.ipc.postMessage;
            window.isWry = true;
            window.invoke = async (cmd, args = {{}}) => {{
                return new Promise((resolve, reject) => {{
                    const id = Math.random().toString(36).substring(7);
                    const handler = (e) => {{
                        if (e.detail && e.detail.id === id) {{
                            window.removeEventListener('ipc-reply', handler);
                            if (e.detail.error) reject(e.detail.error);
                            else resolve(e.detail.result);
                        }}
                    }};
                    window.addEventListener('ipc-reply', handler);
                    originalPostMessage(JSON.stringify({{ id, cmd, args }}));
                }});
            }};
            // Set initial settings synchronously so React can read on mount
            window.__SR_INITIAL_THEME__ = '{init_theme}';
            window.__SR_INITIAL_LANG__ = '{init_lang}';
            window.__SR_INITIAL_PROJECT_LIMIT__ = {init_project_limit};
            window.__SR_INITIAL_UPLOAD_LIMIT__ = {init_upload_limit};
            {test_harness_init}
            document.title = 'SGT Record';
            if (document.documentElement) {{
                if ('{init_theme}' === 'dark') {{
                    document.documentElement.classList.add('dark');
                }} else {{
                    document.documentElement.classList.remove('dark');
                }}
            }}
        }})();
    "#
        );

        let webview_result = build_webview(
            hwnd,
            &wrapper,
            &font_style_tag,
            themed_html_root,
            webview_background_rgba,
            &init_script,
        );

        let webview = match webview_result {
            Ok(wv) => wv,
            Err(e) => {
                eprintln!("Failed to create ScreenRecord WebView: {:?}", e);
                let _ = DestroyWindow(hwnd);
                SR_HWND = SendHwnd::default();
                super::IS_WARMED_UP = false;
                super::IS_INITIALIZING = false;
                return;
            }
        };
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let _ = webview.set_bounds(Rect {
            position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(0, 0)),
            size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(
                (r.right - r.left).max(0) as u32,
                (r.bottom - r.top).max(0) as u32,
            )),
        });

        SR_WEBVIEW.with(|wv| {
            *wv.borrow_mut() = Some(webview);
        });

        super::IS_WARMED_UP = true;
        super::startup_trace::log("webview-created");

        let port = ipc::start_global_media_server().unwrap_or(0);
        SERVER_PORT.store(port, std::sync::atomic::Ordering::SeqCst);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }

        SR_WEBVIEW.with(|wv| {
            *wv.borrow_mut() = None;
        });
        SR_WEB_CONTEXT.with(|ctx| {
            *ctx.borrow_mut() = None;
        });
        SR_HWND = SendHwnd::default();
        super::IS_WARMED_UP = false;
        super::IS_INITIALIZING = false;
        super::close_show::finish_window(super::window_proc::take_close_attempt());
    }
}

unsafe fn build_webview(
    hwnd: HWND,
    wrapper: &HwndWrapper,
    font_style_tag: &str,
    themed_html_root: &str,
    webview_background_rgba: (u8, u8, u8, u8),
    init_script: &str,
) -> Result<wry::WebView, wry::Error> {
    let init = crate::overlay::webview_init::acquire("screen-record");
    let result = SR_WEB_CONTEXT.with(|ctx| {
        let mut ctx_ref = ctx.borrow_mut();
        let font_style_tag = font_style_tag.to_string();
        let themed_html_root = themed_html_root.to_string();
        let mut builder = WebViewBuilder::new_with_web_context(ctx_ref.as_mut().unwrap())
            .with_background_color(webview_background_rgba)
            .with_custom_protocol("screenrecord".to_string(), {
                let font_style_tag = font_style_tag.clone();
                let themed_html_root = themed_html_root.clone();
                move |_id, request| {
                    let path = request.uri().path();
                    if let Some(bytes) = try_read_runtime_cursor_svg(path) {
                        return wnd_http_response(200, "image/svg+xml", Cow::Owned(bytes));
                    }
                    if let Some((bytes, mime)) = try_read_downloaded_bg(path) {
                        return wnd_http_response(200, mime, Cow::Owned(bytes));
                    }
                    let (content, mime) = if path == "/" || path == "/index.html" {
                        // Inject initial theme class and font CSS into HTML <head> before React mounts.
                        let Some(index_html) = embedded_assets::index_html() else {
                            return wnd_http_response(
                                503,
                                "text/plain",
                                Cow::Borrowed(b"Recorder interface unavailable".as_slice()),
                            );
                        };
                        let html = String::from_utf8_lossy(&index_html);
                        let themed = html.replace("<html lang=\"en\">", &themed_html_root);
                        let modified =
                            themed.replace("</head>", &format!("{font_style_tag}</head>"));
                        (Cow::Owned(modified.into_bytes()), "text/html")
                    } else if let Some((bytes, mime)) = embedded_assets::lookup_packaged_asset(path)
                    {
                        (Cow::Owned(bytes), mime)
                    } else {
                        return wnd_http_response(
                            404,
                            "text/plain",
                            Cow::Borrowed(b"Not Found".as_slice()),
                        );
                    };
                    wnd_http_response(200, mime, content)
                }
            })
            .with_initialization_script(init_script)
            .with_ipc_handler({
                let send_hwnd = SendHwnd(hwnd);
                move |msg: wry::http::Request<String>| {
                    handle_ipc_message(msg, send_hwnd);
                }
            })
            .with_url("screenrecord://localhost/index.html");

        let debug_port = std::env::var("SGT_RECORDER_WEBVIEW2_DEBUG_PORT")
            .ok()
            .and_then(|raw| raw.parse::<u16>().ok())
            .filter(|port| *port > 0);
        if let Some(port) = debug_port {
            crate::log_info!("[ScreenRecord] WebView2 smoke debugging enabled on port {port}");
        }
        builder = builder.with_additional_browser_args(webview_browser_args(debug_port));

        builder.build_as_child(wrapper)
    });
    init.finish(result.is_ok());
    if let Ok(webview) = &result {
        crate::overlay::webview_diagnostics::attach_webview2_diagnostics(
            "screen-record",
            hwnd,
            webview,
        );
    }
    result
}

fn webview_browser_args(debug_port: Option<u16>) -> String {
    let mut args = format!(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --disk-cache-size={WEBVIEW_DISK_CACHE_BYTES} --media-cache-size={WEBVIEW_MEDIA_CACHE_BYTES}"
    );
    if let Some(port) = debug_port {
        args.push_str(&format!(
            " --remote-debugging-port={port} --remote-debugging-address=127.0.0.1"
        ));
    }
    args
}

fn handle_ipc_message(msg: wry::http::Request<String>, send_hwnd: SendHwnd) {
    let body = msg.body().as_str();
    if body.len() > MAX_IPC_JSON_BYTES {
        eprintln!(
            "[IPC] Rejected body over {} MiB",
            MAX_IPC_JSON_BYTES / (1024 * 1024)
        );
        return;
    }
    let hwnd = send_hwnd.0;
    unsafe {
        if body == "drag_window" {
            crate::overlay::utils::begin_window_drag(hwnd);
        } else if let Some(dir) = body.strip_prefix("resize_") {
            let ht = match dir {
                "n" => HTTOP as usize,
                "s" => HTBOTTOM as usize,
                "w" => HTLEFT as usize,
                "e" => HTRIGHT as usize,
                "nw" => HTTOPLEFT as usize,
                "ne" => HTTOPRIGHT as usize,
                "sw" => HTBOTTOMLEFT as usize,
                "se" => HTBOTTOMRIGHT as usize,
                _ => 0,
            };
            if ht != 0 {
                let _ = ReleaseCapture();
                let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(ht)), Some(LPARAM(0)));
            }
        } else if body == "minimize_window" {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        } else if body == "toggle_maximize" {
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
        } else if body == "close_window" {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        } else if body == "enter_fullscreen" {
            handle_enter_fullscreen(hwnd);
        } else if body == "exit_fullscreen" {
            handle_exit_fullscreen(hwnd);
        } else if let Ok(req) = {
            let t0 = std::time::Instant::now();
            let r = serde_json::from_str::<IpcRequest>(body);
            let elapsed = t0.elapsed();
            if elapsed.as_millis() > 50 {
                eprintln!(
                    "[IPC] Body parse: {:.0}ms ({}KB)",
                    elapsed.as_secs_f64() * 1000.0,
                    body.len() / 1024
                );
            }
            r
        } {
            let id = req.id;
            let cmd = req.cmd;
            let args = req.args;
            let target_hwnd_val = send_hwnd.as_isize();
            if id.len() > 128
                || cmd.len() > 128
                || !cmd.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-')
                })
            {
                post_ipc_reply(
                    target_hwnd_val,
                    id,
                    Err("Invalid IPC request id or command".into()),
                );
                return;
            }
            let previous = IPC_JOBS_IN_FLIGHT.fetch_add(1, Ordering::AcqRel);
            if previous >= MAX_CONCURRENT_IPC_JOBS {
                IPC_JOBS_IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
                post_ipc_reply(
                    target_hwnd_val,
                    id,
                    Err("Recorder is busy; wait for an active request to finish".into()),
                );
                return;
            }
            let failure_id = id.clone();
            let recording_generation = super::shutdown::recording_generation();
            let spawn_result = thread::Builder::new()
                .name(format!("recorder-ipc-{cmd}"))
                .spawn(move || {
                    let _guard = IpcJobGuard;
                    let result = if cmd == "start_recording" {
                        super::shutdown::start_recording_with_generation(
                            &args,
                            recording_generation,
                        )
                    } else {
                        handle_ipc_command(cmd, args)
                    };
                    post_ipc_reply(target_hwnd_val, id, result);
                });
            if let Err(error) = spawn_result {
                IPC_JOBS_IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
                post_ipc_reply(
                    target_hwnd_val,
                    failure_id,
                    Err(format!("Failed to start recorder request: {error}").into()),
                );
            }
        }
    }
}

unsafe fn handle_enter_fullscreen(hwnd: HWND) {
    unsafe {
        // Save current window rect so we can restore it on exit
        let mut rect = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        *PRE_FULLSCREEN_RECT.lock().unwrap() = Some((rect.left, rect.top, rect.right, rect.bottom));
        // Expand to the full monitor rect (covers taskbar too)
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut mi);
        let r = mi.rcMonitor;
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

unsafe fn handle_exit_fullscreen(hwnd: HWND) {
    unsafe {
        let saved = PRE_FULLSCREEN_RECT.lock().unwrap().take();
        if let Some((l, t, r, b)) = saved {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_NOTOPMOST),
                l,
                t,
                r - l,
                b - t,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        } else {
            // Fallback: just remove topmost without moving
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(test)]
mod browser_args_tests {
    use super::*;

    #[test]
    fn production_browser_args_bound_disposable_caches() {
        let args = webview_browser_args(None);
        assert!(args.contains("--disk-cache-size=33554432"));
        assert!(args.contains("--media-cache-size=16777216"));
        assert!(!args.contains("--remote-debugging-port"));
    }

    #[test]
    fn smoke_browser_args_keep_cache_bounds_and_loopback_debugging() {
        let args = webview_browser_args(Some(9333));
        assert!(args.contains("--disk-cache-size=33554432"));
        assert!(args.contains("--media-cache-size=16777216"));
        assert!(args.contains("--remote-debugging-port=9333"));
        assert!(args.contains("--remote-debugging-address=127.0.0.1"));
    }
}
