use crate::overlay::app_window_host;
use crate::win_types::HwndWrapper;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use wry::DragDropEvent;
use wry::WebViewBuilderExtWindows;

/// CSS pixels.
const MIN_WINDOW_WIDTH: f64 = 760.0;
const MIN_WINDOW_HEIGHT: f64 = 520.0;

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedWindowSize {
    width: i32,
    height: i32,
}

fn is_supported_image(path: &std::path::Path) -> bool {
    crate::overlay::creation_file_dialogs::is_supported_image_path(path)
}

fn set_file_drag_active(active: bool) {
    super::WEBVIEW.with(|slot| {
        if let Some(webview) = slot.borrow().as_ref() {
            let _ = webview.evaluate_script(&format!(
                "window.handleNativeFileDrag?.({});",
                if active { "true" } else { "false" }
            ));
        }
    });
}

fn handle_file_drop(event: DragDropEvent) -> bool {
    match event {
        DragDropEvent::Enter { paths, .. } => {
            set_file_drag_active(paths.iter().any(|path| is_supported_image(path)));
        }
        DragDropEvent::Drop { paths, .. } => {
            set_file_drag_active(false);
            let paths = super::admit_dropped_images(paths)
                .unwrap_or_default()
                .into_iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            if !paths.is_empty()
                && let Ok(payload) = serde_json::to_string(&paths)
            {
                super::WEBVIEW.with(|slot| {
                    if let Some(webview) = slot.borrow().as_ref() {
                        let _ = webview
                            .evaluate_script(&format!("window.handleNativeFileDrop?.({payload});"));
                    }
                });
            }
        }
        DragDropEvent::Leave => set_file_drag_active(false),
        _ => {}
    }
    true
}

pub(super) fn show() {
    if let Some(hwnd) = super::WINDOW.ready_hwnd() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), super::WM_APP_SHOW, WPARAM(0), LPARAM(0));
        }
        return;
    }
    if let Some(generation) = super::WINDOW.try_claim() {
        crate::overlay::creation_close::reset_product(super::product_key());
        crate::bg_thread::spawn(move || unsafe { internal_create_loop(generation) });
    }
    crate::bg_thread::spawn(|| {
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if let Some(hwnd) = super::WINDOW.ready_hwnd() {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), super::WM_APP_SHOW, WPARAM(0), LPARAM(0));
                }
                return;
            }
        }
    });
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if let Some(result) =
            app_window_host::handle_frame_message(hwnd, msg, wparam, lparam, || {
                resize_webview(hwnd);
            })
        {
            return result;
        }
        match msg {
            super::WM_APP_SHOW => {
                refresh_window_chrome(hwnd);
                app_window_host::present_window(hwnd);
                LRESULT(0)
            }
            super::WM_APP_SYNC => {
                refresh_window_chrome(hwnd);
                LRESULT(0)
            }
            super::WM_APP_IPC_REPLY => {
                super::ipc::flush_replies(hwnd);
                LRESULT(0)
            }
            super::WM_APP_PREVIEW_REPLY => {
                super::ipc::flush_preview_replies(hwnd);
                LRESULT(0)
            }
            WM_NCHITTEST => app_window_host::resize_hit_test(
                hwnd,
                lparam,
                app_window_host::scaled_border(hwnd, 7),
            ),
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                let area = crate::overlay::display_placement::window_work_area(hwnd);
                (info.ptMinTrackSize.x, info.ptMinTrackSize.y) = area.physical_size(
                    MIN_WINDOW_WIDTH,
                    MIN_WINDOW_HEIGHT,
                    crate::overlay::display_placement::window_scale(hwnd),
                );
                LRESULT(0)
            }
            WM_EXITSIZEMOVE => {
                save_window_size(hwnd);
                LRESULT(0)
            }
            WM_CLOSE => {
                if wparam.0 != 0 && !crate::overlay::creation_close::accept_retry(hwnd, wparam.0) {
                    return LRESULT(0);
                }
                save_window_size(hwnd);
                crate::overlay::creation_preview::unregister_async_target(hwnd);
                crate::overlay::creation_commands::unregister(hwnd);
                if super::shutdown() {
                    crate::overlay::creation_close::clear(hwnd);
                    let _ = DestroyWindow(hwnd);
                } else {
                    crate::log_info!(
                        "[Creation window] Close is waiting for durable cancellation."
                    );
                    crate::overlay::creation_close::schedule(hwnd);
                }
                LRESULT(0)
            }
            super::WM_APP_REMOVE => {
                save_window_size(hwnd);
                crate::overlay::creation_preview::unregister_async_target(hwnd);
                crate::overlay::creation_commands::unregister(hwnd);
                if super::shutdown() {
                    crate::overlay::creation_close::clear(hwnd);
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                crate::overlay::creation_close::clear(hwnd);
                crate::overlay::creation_preview::unregister_async_target(hwnd);
                crate::overlay::creation_commands::unregister(hwnd);
                if super::WINDOW.is_ready_window(hwnd) {
                    let _ = super::shutdown();
                }
                super::WEBVIEW.with(|webview| {
                    *webview.borrow_mut() = None;
                });
                super::ASSET_PACK.with(|slot| *slot.borrow_mut() = None);
                super::WINDOW.release_window(hwnd);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe fn internal_create_loop(generation: u64) {
    let (cursor, area) = crate::overlay::display_placement::cursor_work_area();
    let scale = crate::overlay::display_placement::scale_at_point(cursor);
    let (default_width, default_height) =
        area.window_size((0.56, 0.64), (900.0, 620.0), (1200.0, 860.0), scale);
    let (min_width, min_height) = area.physical_size(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, scale);
    let saved = load_window_size().unwrap_or(SavedWindowSize {
        width: default_width,
        height: default_height,
    });
    let width = saved.width.clamp(min_width, area.width);
    let height = saved.height.clamp(min_height, area.height);
    let rect = area.centered(width, height);

    let hwnd = unsafe {
        app_window_host::create_borderless_window(
            &super::REGISTER_CLASS,
            super::window_class_name(),
            &super::window_title(),
            rect,
            Some(window_proc),
        )
        .unwrap_or_default()
    };

    if hwnd.is_invalid() {
        super::WINDOW.release(generation);
        return;
    }
    if !super::WINDOW.publish_hwnd(generation, hwnd) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    }
    crate::overlay::creation_preview::register_async_target(hwnd);
    super::ipc::register_commands(hwnd);

    unsafe { app_window_host::apply_rounded_chrome(hwnd, true) };
    refresh_window_chrome(hwnd);

    let wrapper = HwndWrapper(hwnd);
    let is_dark = crate::overlay::is_dark_mode();
    let background = if is_dark {
        (30, 30, 46, 255)
    } else {
        (244, 248, 247, 255)
    };
    let theme_name = if is_dark { "dark" } else { "light" };
    let language = super::current_ui_language();
    let host_context = serde_json::json!({ "theme": theme_name, "language": language });
    let init_script = crate::webview_bridge::build_invoke_init_script(
        true,
        "",
        &format!(
            "window.__SGT_CONTEXT__ = {host_context};\n    if (document.documentElement) {{\n        document.documentElement.dataset.theme = window.__SGT_CONTEXT__.theme;\n        document.documentElement.lang = window.__SGT_CONTEXT__.language;\n    }}"
        ),
    );

    let (inlined_html, web_asset_pack) = match super::assets::build_inlined_html() {
        Ok(assets) => assets,
        Err(error) => {
            crate::log_info!("[Creation window] Could not open interface assets: {error}");
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            super::WINDOW.release(generation);
            return;
        }
    };
    let page_url = crate::overlay::html_components::font_manager::store_html_page(inlined_html);

    let webview_result = super::WEB_CONTEXT.with(|context| {
        let mut context_ref = context.borrow_mut();
        if context_ref.is_none() {
            *context_ref = Some(crate::overlay::webview_runtime::create_context(
                crate::overlay::webview_runtime::creation_profile(),
            ));
        }

        let product_key = super::product_key();
        let webview_result = {
            let init = crate::overlay::webview_init::acquire(product_key);
            let url = page_url.as_deref().unwrap_or("about:blank");
            let allowed_url = url.to_string();
            let mut builder = context_ref
                .as_mut()
                .unwrap()
                .builder()
                .with_background_color(background)
                .with_asynchronous_custom_protocol(
                    "sgtcreation".to_string(),
                    |_id, request, responder| {
                        crate::overlay::creation_preview_protocol::request(request, responder)
                    },
                )
                .with_initialization_script(&init_script)
                .with_ipc_handler(move |request: wry::http::Request<String>| {
                    super::ipc::handle_ipc(hwnd, request.body());
                })
                .with_navigation_handler(move |requested: String| {
                    requested
                        .split('#')
                        .next()
                        .is_some_and(|value| value == allowed_url)
                })
                .with_drag_drop_handler(handle_file_drop)
                .with_url(url);
            if let Some((port, arguments)) =
                crate::overlay::webview_runtime::creation_debug_browser_args()
            {
                builder = builder.with_additional_browser_args(arguments);
                crate::log_info!(
                    "[CreationWebView] product={product_key} test debugging enabled on port {port}"
                );
            }
            let result = builder.build_as_child(&wrapper);
            init.finish(result.is_ok());
            result
        };

        let webview = webview_result?;
        crate::overlay::webview_diagnostics::attach_webview2_diagnostics(
            product_key,
            hwnd,
            &webview,
        );
        super::WEBVIEW.with(|slot| *slot.borrow_mut() = Some(webview));
        super::ASSET_PACK.with(|slot| *slot.borrow_mut() = Some(web_asset_pack));
        Ok::<(), wry::Error>(())
    });
    if let Err(error) = webview_result {
        crate::log_info!("[Creation window] Could not create interface: {error}");
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        super::WINDOW.release(generation);
        super::WEB_CONTEXT.with(|context| *context.borrow_mut() = None);
        return;
    }

    resize_webview(hwnd);

    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    super::WINDOW.mark_ready(generation);

    unsafe {
        app_window_host::pump_message_loop();
        super::WEBVIEW.with(|webview| {
            *webview.borrow_mut() = None;
        });
        super::WEB_CONTEXT.with(|context| {
            *context.borrow_mut() = None;
        });
    }
    super::WINDOW.release(generation);
}

fn refresh_window_chrome(hwnd: HWND) {
    let is_dark = app_window_host::refresh_icon_and_title(hwnd, &super::window_title());
    let context = serde_json::json!({
        "theme": if is_dark { "dark" } else { "light" },
        "language": super::current_ui_language(),
    });
    super::WEBVIEW.with(|slot| {
        if let Some(webview) = slot.borrow().as_ref() {
            let _ = webview.evaluate_script(&format!("window.applyHostContext?.({context});"));
        }
    });
}

fn window_size_path() -> std::path::PathBuf {
    crate::paths::app_runtime_local_data_dir().join(super::WINDOW_SIZE_FILE)
}

fn load_window_size() -> Option<SavedWindowSize> {
    let value = std::fs::read_to_string(window_size_path()).ok()?;
    serde_json::from_str(&value).ok()
}

unsafe fn save_window_size(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            return;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let size = SavedWindowSize {
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        };
        if let Ok(contents) = serde_json::to_string(&size) {
            let path = window_size_path();
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(path, contents);
        }
    }
}

fn resize_webview(hwnd: HWND) {
    super::WEBVIEW.with(|webview| {
        if let Some(webview) = webview.borrow().as_ref() {
            app_window_host::resize_webview(hwnd, webview);
        }
    });
}
