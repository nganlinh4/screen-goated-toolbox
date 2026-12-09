use crate::overlay::app_window_host;
use crate::win_types::HwndWrapper;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;
use wry::WebViewBuilder;

pub(super) fn show() {
    if let Some(hwnd) = super::WINDOW.ready_hwnd() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), super::WM_APP_SHOW, WPARAM(0), LPARAM(0));
        }
        return;
    }
    if let Some(generation) = super::WINDOW.try_claim() {
        std::thread::spawn(move || unsafe { internal_create_loop(generation) });
    }
    std::thread::spawn(|| {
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

pub(super) fn close_if_open() -> bool {
    let Some(hwnd) = super::WINDOW.hwnd() else {
        return false;
    };
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    true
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
                super::state::with_state(|state| {
                    state.applied = super::current_settings();
                    state.draft = state.applied.clone();
                    state.last_error = None;
                    state.hotkey_error = None;
                    state.normalize();
                });
                refresh_window_chrome(hwnd);
                super::state::sync_to_webview();
                app_window_host::present_window(hwnd);
                super::auto_start_if_possible();
                LRESULT(0)
            }
            super::WM_APP_SYNC => {
                super::state::sync_to_webview();
                LRESULT(0)
            }
            super::WM_APP_METER => {
                super::state::meter::arm(hwnd, wparam.0);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == super::state::meter::TIMER_ID => {
                super::state::meter::flush(hwnd);
                LRESULT(0)
            }
            WM_CLOSE => {
                super::runtime::stop_session();
                super::publish_connection(
                    super::TranslationGummyConnectionState::Stopped,
                    false,
                    None,
                );
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                super::state::meter::reset(hwnd);
                super::runtime::stop_session();
                super::WEBVIEW.with(|webview| {
                    *webview.borrow_mut() = None;
                });
                super::WINDOW.release_window(hwnd);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Opening size: a share of the work area, bounded in CSS pixels so the layout
/// gets the same room at every display scale.
fn initial_size(area: crate::overlay::display_placement::WorkArea, scale: f64) -> (i32, i32) {
    let css_width = (f64::from(area.width) / scale * 0.30).clamp(480.0, 620.0);
    let css_height = (f64::from(area.height) / scale * 0.36).clamp(340.0, 440.0);
    area.physical_size(css_width, css_height, scale)
}

unsafe fn internal_create_loop(generation: u64) {
    let area = crate::overlay::display_placement::primary_work_area();
    let (width, height) = initial_size(area, crate::overlay::display_placement::primary_scale());
    let rect = area.centered(width, height);
    let title = crate::gui::locale::LocaleText::get(&super::current_ui_language())
        .translation_gummy
        .translation_gummy_title;

    let hwnd = unsafe {
        app_window_host::create_borderless_window(
            &super::REGISTER_CLASS,
            w!("TranslationGummyWindowClass"),
            title,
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
    super::state::meter::bind(hwnd);

    unsafe { app_window_host::apply_rounded_chrome(hwnd, true) };
    refresh_window_chrome(hwnd);

    let wrapper = HwndWrapper(hwnd);
    let initial_payload = super::state::payload_json().unwrap_or_else(|| "null".to_string());
    let is_dark = crate::overlay::is_dark_mode();
    let background = if is_dark {
        (17, 18, 26, 255)
    } else {
        (246, 247, 251, 255)
    };
    let theme_name = if is_dark { "dark" } else { "light" };
    let init_script = format!(
        r#"
        (function() {{
            const originalPostMessage = window.ipc.postMessage;
            window.isWry = true;
            window.__TG_INITIAL_STATE__ = {initial_payload};
            window.invoke = async (cmd, args = {{}}) => {{
                return new Promise((resolve, reject) => {{
                    const id = Math.random().toString(36).slice(2);
                    const handler = (event) => {{
                        if (event.detail && event.detail.id === id) {{
                            window.removeEventListener('ipc-reply', handler);
                            if (event.detail.error) reject(event.detail.error);
                            else resolve(event.detail.result);
                        }}
                    }};
                    window.addEventListener('ipc-reply', handler);
                    originalPostMessage(JSON.stringify({{ id, cmd, args }}));
                }});
            }};
            if (document.documentElement) document.documentElement.dataset.theme = '{theme_name}';
        }})();
        "#
    );

    // Build inlined HTML and serve via the shared font server
    // so this WebView joins the shared browser process (same user data dir + origin)
    let inlined_html = super::assets::build_inlined_html();
    let page = crate::overlay::html_components::font_manager::store_html_page(inlined_html)
        .and_then(|url| crate::overlay::trusted_page::TrustedPage::new(&url));

    super::WEB_CONTEXT.with(|context| {
        let mut context_ref = context.borrow_mut();
        if context_ref.is_none() {
            *context_ref = Some(crate::overlay::webview_runtime::create_context(
                crate::overlay::webview_runtime::Profile::Common,
            ));
        }

        let Some(page) = page else {
            crate::log_info!("[TranslationGummy] Could not serve the interface page");
            return;
        };
        let webview_result = {
            let init = crate::overlay::webview_init::acquire("translation-gummy");
            let ipc_page = page.clone();
            let navigation_page = page.clone();
            let builder = WebViewBuilder::new_with_web_context(context_ref.as_mut().unwrap())
                .with_background_color(background)
                .with_initialization_script(&init_script)
                .with_ipc_handler(move |request: wry::http::Request<String>| {
                    if ipc_page.allow_ipc(&request.uri().to_string()) {
                        super::ipc::handle_ipc(hwnd, request.body());
                    }
                })
                .with_navigation_handler(move |url| navigation_page.allow_navigation(&url))
                .with_url(page.url());

            let result = builder.build_as_child(&wrapper);
            init.finish(result.is_ok());
            result
        };

        if let Ok(webview) = webview_result {
            crate::overlay::webview_diagnostics::attach_webview2_diagnostics(
                "translation-gummy",
                hwnd,
                &webview,
            );
            super::WEBVIEW.with(|slot| *slot.borrow_mut() = Some(webview));
        }
    });

    resize_webview(hwnd);

    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    super::WINDOW.mark_ready(generation);
    super::state::sync_to_webview();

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
    let title = crate::gui::locale::LocaleText::get(&super::current_ui_language())
        .translation_gummy
        .translation_gummy_title;
    app_window_host::refresh_icon_and_title(hwnd, title);
}

fn resize_webview(hwnd: HWND) {
    super::WEBVIEW.with(|webview| {
        if let Some(webview) = webview.borrow().as_ref() {
            app_window_host::resize_webview(hwnd, webview);
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::overlay::display_placement::WorkArea;

    #[test]
    fn opening_size_keeps_its_css_room_on_a_high_scale_monitor() {
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 3840,
            height: 2100,
        };
        let (width, height) = super::initial_size(area, 2.0);
        assert_eq!((width, height), (1152, 756));
        assert!(f64::from(width) / 2.0 >= 480.0 && f64::from(height) / 2.0 >= 340.0);
        let laptop = WorkArea {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        assert_eq!(super::initial_size(laptop, 1.0), (576, 372));
    }
}
