use crate::component_registry::web_assets::{WebAssetComponent, open_inlined_html};
use crate::overlay::app_window_host;
use crate::win_types::{HwndWrapper, SendHwnd};
use std::rc::Rc;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::{
    PDJ_ASSET_PACK, PDJ_FRAME, PDJ_MUSIC, PDJ_WEB_CONTEXT, PDJ_WEBVIEW, REGISTER_PDJ_CLASS,
    WM_APP_MUSIC_NEWS, WM_APP_SHOW, WM_APP_UPDATE_SETTINGS, clear_pdj_webview, lifecycle,
    music::Music, page, with_pdj_webview,
};

/// Smaller than this, the shelf has no room for its bottles.
const LEAST_SIZE: (f64, f64) = (480.0, 320.0);
const FRAME_FILE: &str = "prompt-dj-window.json";

/// The frame, free to use while its window closes.
fn frame() -> Option<Rc<app_window_host::Frame>> {
    PDJ_FRAME.with_borrow(Clone::clone)
}

/// The colour of the water in `promptdj-midi/index.css`.
fn water(dark: bool) -> (u8, u8, u8) {
    if dark {
        (0x0b, 0x10, 0x30)
    } else {
        (0xf3, 0xf8, 0xf9)
    }
}

fn tell_page(news: &[serde_json::Value]) {
    if !news.is_empty() {
        with_pdj_webview(|webview| {
            let _ = webview.evaluate_script(&page::tell(news));
        });
    }
}

fn push_settings(hwnd: HWND) {
    // Update lang and theme
    let (lang, theme_mode) = {
        let app = crate::win_raii::lock_unpoisoned(&crate::APP);
        (
            app.config.ui_language.clone(),
            app.config.theme_mode.clone(),
        )
    };

    let theme_str = theme_mode.as_web_str();

    // Update window icon based on theme
    let is_dark = theme_str == "dark";
    crate::gui::utils::set_window_icon(hwnd, is_dark);
    if let Some(frame) = frame() {
        frame.set_backdrop(water(is_dark));
    }

    tell_page(&[page::settings(&lang, theme_str)]);
}

unsafe extern "system" fn pdj_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if let Some(result) = frame().and_then(|frame| frame.handle(msg, wparam, lparam)) {
            return result;
        }
        if let Some(result) =
            app_window_host::handle_frame_message(hwnd, msg, wparam, lparam, || {
                with_pdj_webview(|webview| app_window_host::resize_webview(hwnd, webview));
            })
        {
            return result;
        }
        match msg {
            WM_APP_SHOW => {
                let show = lifecycle::STATE
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .can_show(SendHwnd(hwnd));
                if !show {
                    return LRESULT(0);
                }
                push_settings(hwnd);

                if !lifecycle::STATE
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .can_show(SendHwnd(hwnd))
                {
                    return LRESULT(0);
                }

                if let Some(frame) = frame() {
                    frame.present();
                }
                lifecycle::STATE
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .acknowledge_show(SendHwnd(hwnd), wparam.0);
                LRESULT(0)
            }
            WM_APP_UPDATE_SETTINGS => {
                // Update lang and theme immediately even if hidden
                push_settings(hwnd);
                LRESULT(0)
            }
            WM_APP_MUSIC_NEWS => {
                let news = PDJ_MUSIC.with_borrow(|music| music.as_ref().map(Music::news));
                tell_page(&news.unwrap_or_default());
                LRESULT(0)
            }
            WM_CLOSE => {
                crate::log_info!("[PromptDJ] close requested; destroying window");
                lifecycle::STATE
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .begin_close();
                tell_page(&[page::silence()]);
                if let Some(frame) = frame() {
                    frame.remember();
                }
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PDJ_FRAME.take();
                PDJ_MUSIC.take();
                clear_pdj_webview("WM_DESTROY");
                PDJ_ASSET_PACK.with(|slot| *slot.borrow_mut() = None);
                let mut state = lifecycle::STATE
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                state.begin_close();
                state.hwnd = SendHwnd::default();
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

pub(super) unsafe fn internal_create_pdj_loop() {
    unsafe {
        // 1. Create Window
        let class_name = w!("PromptDJ_Class_Persistent");
        let (cursor, area) = crate::overlay::display_placement::cursor_work_area();
        // The wider the screen, the smaller the share of its height: 72% at 16:9,
        // about 60% at 21:9.
        let aspect_ratio = f64::from(area.width) / f64::from(area.height);
        let height_share = (0.72 - (aspect_ratio - 16.0 / 9.0) * 0.20).clamp(0.50, 0.80);
        let (width, height) = area.window_size(
            (0.70, height_share),
            (1200.0, 550.0),
            (1600.0, 900.0),
            crate::overlay::display_placement::scale_at_point(cursor),
        );
        let rect = area.centered(width, height);

        let (lang, theme_mode) = {
            let app = crate::win_raii::lock_unpoisoned(&crate::APP);
            (
                app.config.ui_language.clone(),
                app.config.theme_mode.clone(),
            )
        };

        let hwnd = app_window_host::create_borderless_window(
            &REGISTER_PDJ_CLASS,
            class_name,
            "SGT DJ",
            rect,
            Some(pdj_wnd_proc),
        )
        .unwrap();

        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        lifecycle::STATE
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .hwnd = SendHwnd(hwnd);

        // Enable rounded corners
        app_window_host::apply_rounded_chrome(hwnd, false);

        // Set Window Icon
        let is_dark = theme_mode.is_dark();
        crate::gui::utils::set_window_icon(hwnd, is_dark);

        let frame = match app_window_host::Frame::attach(hwnd, FRAME_FILE, LEAST_SIZE, |standing| {
            tell_page(&[page::standing(standing)])
        }) {
            Ok(frame) => Rc::new(frame),
            Err(error) => {
                crate::log_info!("[PromptDJ] Could not frame the window: {error}");
                let _ = DestroyWindow(hwnd);
                return;
            }
        };
        frame.set_backdrop(water(is_dark));
        PDJ_FRAME.set(Some(frame.clone()));
        frame.open();

        // 2. Create WebView
        let wrapper = HwndWrapper(hwnd);

        let theme_str = theme_mode.as_web_str();

        let hwnd_ipc = hwnd;

        // Build inlined HTML and serve via the shared font server
        // so this WebView joins the shared browser process (same user data dir + origin)
        let (inlined_html, web_asset_pack) = match open_inlined_html(WebAssetComponent::PromptDj) {
            Ok(assets) => assets,
            Err(error) => {
                crate::log_info!("[PromptDJ] Could not open interface assets: {error}");
                let _ = DestroyWindow(hwnd);
                return;
            }
        };
        let Some(trusted) =
            crate::overlay::html_components::font_manager::store_html_page(inlined_html)
                .and_then(|url| crate::overlay::trusted_page::TrustedPage::new(&url))
        else {
            crate::log_info!("[PromptDJ] Could not serve the interface page");
            let _ = DestroyWindow(hwnd);
            return;
        };
        let init_script = page::tell_at_start(&[
            page::settings(&lang, theme_str),
            page::standing(frame.standing()),
        ]);

        PDJ_WEB_CONTEXT.with(|ctx| {
            if ctx.borrow().is_none() {
                *ctx.borrow_mut() = Some(crate::overlay::webview_runtime::create_context(
                    crate::overlay::webview_runtime::Profile::Common,
                ));
            }
        });

        // Brief delay to ensure window is fully initialized before creating WebView
        std::thread::sleep(std::time::Duration::from_millis(100));

        let webview_result = {
            // LOCK SCOPE: Serialized build to prevent resource contention
            let init = crate::overlay::webview_init::acquire("prompt-dj");
            crate::log_info!("[PromptDJ] Acquired init lock. Building...");

            let build_res = PDJ_WEB_CONTEXT.with(|ctx| {
                let mut ctx_ref = ctx.borrow_mut();
                let ipc_page = trusted.clone();
                let navigation_page = trusted.clone();
                let (red, green, blue) = water(is_dark);
                let framed = frame.clone();
                let builder = ctx_ref
                    .as_mut()
                    .unwrap()
                    .builder()
                    .with_initialization_script(&init_script)
                    .with_background_color((red, green, blue, 255))
                    .with_ipc_handler(move |msg: wry::http::Request<String>| {
                        if !ipc_page.allow_ipc(&msg.uri().to_string()) {
                            return;
                        }
                        let body = msg.body().as_str();
                        match body {
                            "drag_window" => framed.press_title(),
                            "window_menu" => framed.ask_menu(),
                            "maximize_window" => framed.toggle_maximized(),
                            "full_window" => framed.toggle_full(),
                            "minimize_window" => {
                                let _ = ShowWindow(hwnd_ipc, SW_MINIMIZE);
                            }
                            "close_window" => {
                                let _ =
                                    PostMessageW(Some(hwnd_ipc), WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                            _ => {
                                if let Some(button) = page::maximize_button(body) {
                                    return framed.place_button(button);
                                }
                                PDJ_MUSIC.with_borrow(|music| {
                                    if let Some(music) = music {
                                        music.obey(body);
                                    }
                                });
                            }
                        }
                    })
                    .with_navigation_handler(move |url| navigation_page.allow_navigation(&url))
                    .with_url(trusted.url());

                builder.build_as_child(&wrapper)
            });
            crate::log_info!(
                "[PromptDJ] Build finished. Status: {}",
                if build_res.is_ok() { "OK" } else { "ERR" }
            );
            init.finish(build_res.is_ok());
            build_res
        };

        let webview = match webview_result {
            Ok(wv) => wv,
            Err(e) => {
                crate::log_info!("[PromptDJ] Failed to create WebView: {e:?}");
                let _ = DestroyWindow(hwnd);
                return;
            }
        };
        crate::overlay::webview_diagnostics::attach_webview2_diagnostics(
            "prompt-dj",
            hwnd,
            &webview,
        );
        // Initial Resize
        app_window_host::resize_webview(hwnd, &webview);
        frame.lay_out();

        let stored_webview = PDJ_WEBVIEW.with(|wv| match wv.try_borrow_mut() {
            Ok(mut slot) => {
                *slot = Some(webview);
                true
            }
            Err(error) => {
                crate::log_info!("[PromptDJ] failed to store WebView: {}", error);
                false
            }
        });
        if !stored_webview {
            let _ = DestroyWindow(hwnd);
            return;
        }
        PDJ_ASSET_PACK.with(|slot| *slot.borrow_mut() = Some(web_asset_pack));
        match Music::open(SendHwnd(hwnd), WM_APP_MUSIC_NEWS) {
            Ok(music) => PDJ_MUSIC.set(Some(music)),
            Err(error) => {
                crate::log_info!("[PromptDJ] {error:#}");
                let _ = DestroyWindow(hwnd);
                return;
            }
        }

        let ready = {
            let mut state = lifecycle::STATE
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if state.closing || state.hwnd.0 != hwnd {
                false
            } else {
                state.mark_ready();
                if state.removing {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                } else if state.has_pending_show() {
                    let _ = PostMessageW(
                        Some(hwnd),
                        WM_APP_SHOW,
                        WPARAM(state.show_generation),
                        LPARAM(0),
                    );
                }
                true
            }
        };
        if !ready {
            clear_pdj_webview("window destroyed during setup");
            PDJ_ASSET_PACK.with(|slot| *slot.borrow_mut() = None);
            return;
        }

        // 3. Message Loop
        app_window_host::pump_message_loop();

        clear_pdj_webview("message loop exit");
        PDJ_ASSET_PACK.with(|slot| *slot.borrow_mut() = None);
    }
}
