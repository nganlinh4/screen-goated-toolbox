// --- TEXT SELECTION WINDOW ---
// Native selection controller. Rendering belongs to the status compositor.

mod message_pump;
mod wnd_proc;
mod worker;

use super::clipboard::keyboard_hook_proc;
use super::html::get_localized_badge_text;
use super::state::*;
use crate::APP;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// Cadence of cursor, drag-select and badge polling while the badge is visible.
const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(16);

pub fn internal_create_tag_thread() {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        let class_name = w!("SGT_TextSelection_Controller");

        REGISTER_TAG_CLASS.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd_proc::tag_wnd_proc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                lpszClassName: class_name,
                style: CS_HREDRAW | CS_VREDRAW,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);
        });

        let park = crate::overlay::shell_policy::OFFSCREEN_PARK_COORD;
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            class_name,
            w!("SGT Tag"),
            WS_POPUP,
            park,
            park,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .and_then(crate::overlay::shell_policy::prepare)
        .unwrap_or_default();

        if hwnd.is_invalid() {
            IS_WARMING_UP.store(false, Ordering::SeqCst);
            return;
        }

        let (initial_is_dark, lang) = {
            let app = APP.lock().unwrap();
            (
                app.config.theme_mode.is_dark(),
                app.config.ui_language.clone(),
            )
        };

        let initial_text = match lang.as_str() {
            "vi" => "Bôi đen văn bản...",
            "ko" => "텍스트 선택...",
            _ => "Select text...",
        };
        *INITIAL_TEXT_GLOBAL.lock().unwrap() = initial_text.to_string();
        crate::overlay::status_compositor::update_theme(initial_is_dark);

        TAG_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        IS_WARMED_UP.store(true, Ordering::SeqCst);
        IS_WARMING_UP.store(false, Ordering::SeqCst);

        super::dispatch_pending_text_selection_show(hwnd);

        if IMAGE_CONTINUOUS_PENDING_SHOW.swap(false, Ordering::SeqCst) {
            let _ = PostMessageW(Some(hwnd), WM_APP_SHOW_IMAGE_BADGE, WPARAM(0), LPARAM(0));
        }

        let mut msg = MSG::default();
        let mut visible = false;
        let mut current_is_dark = initial_is_dark;
        let mut last_sent_is_selecting = false;

        loop {
            if visible {
                if !message_pump::drain_messages() {
                    break;
                }

                // KEY HELD SYNC (POLLING)
                let trigger = TRIGGER_VK_CODE.load(Ordering::SeqCst);
                if trigger != 0 {
                    let is_physically_down =
                        (GetAsyncKeyState(trigger as i32) as u16 & 0x8000) != 0;
                    if !is_physically_down && IS_HOTKEY_HELD.load(Ordering::SeqCst) {
                        IS_HOTKEY_HELD.store(false, Ordering::SeqCst);
                    }
                }
            } else if GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                break;
            }

            let is_actually_visible = IsWindowVisible(hwnd).as_bool();

            if is_actually_visible != visible {
                visible = is_actually_visible;
                let mut state = SELECTION_STATE.lock().unwrap();
                if visible {
                    if state.hook_handle.is_invalid() {
                        let hook = crate::overlay::shell_policy::HookGuard::install(
                            WH_KEYBOARD_LL,
                            Some(keyboard_hook_proc),
                            Some(GetModuleHandleW(None).unwrap().into()),
                        );
                        if let Ok(h) = hook {
                            state.hook_handle = h.into_raw();
                        }
                    }

                    last_sent_is_selecting = false;

                    let new_is_dark = crate::overlay::is_dark_mode();
                    if new_is_dark != current_is_dark {
                        current_is_dark = new_is_dark;
                        crate::overlay::status_compositor::update_theme(current_is_dark);
                    }

                    let is_continuous = crate::overlay::continuous_mode::is_active();
                    let lang = APP.lock().unwrap().config.ui_language.clone();
                    let badge_text = get_localized_badge_text(&lang, is_continuous);
                    crate::overlay::status_compositor::selection_update(false, badge_text);
                } else if !crate::overlay::continuous_mode::is_active()
                    && !state.hook_handle.is_invalid()
                {
                    let _ = UnhookWindowsHookEx(state.hook_handle);
                    state.hook_handle = HHOOK::default();
                }
            }

            if visible {
                if TAG_ABORT_SIGNAL.load(Ordering::SeqCst) {
                    crate::overlay::status_compositor::selection_hide();
                    crate::overlay::status_compositor::image_badge_hide();
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    continue;
                }

                let new_is_dark = crate::overlay::is_dark_mode();
                if new_is_dark != current_is_dark {
                    current_is_dark = new_is_dark;
                    crate::overlay::status_compositor::update_theme(current_is_dark);
                }

                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let area = crate::overlay::display_placement::work_area_at_point(pt);
                let scale = crate::overlay::display_placement::primary_scale();
                let badge = area.near_point(
                    pt,
                    OFFSET_X,
                    OFFSET_Y,
                    (f64::from(BADGE_WIDTH) * scale).round() as i32,
                    (f64::from(BADGE_HEIGHT) * scale).round() as i32,
                );

                crate::overlay::status_compositor::selection_position(
                    crate::overlay::status_compositor::physical_rect(
                        badge.left,
                        badge.top,
                        badge.right - badge.left,
                        badge.bottom - badge.top,
                    ),
                );

                // EARLY CONTINUOUS MODE TRIGGER
                let cm_active = crate::overlay::continuous_mode::is_active();
                let session_activated = CONTINUOUS_ACTIVATED_THIS_SESSION.load(Ordering::SeqCst);
                let image_badge_visible = IMAGE_CONTINUOUS_BADGE_VISIBLE.load(Ordering::SeqCst);

                if !cm_active && !session_activated && !image_badge_visible {
                    let heartbeat = crate::overlay::continuous_mode::was_triggered_recently(2000);
                    if heartbeat {
                        HOLD_DETECTED_THIS_SESSION.store(true, Ordering::SeqCst);
                    }

                    if HOLD_DETECTED_THIS_SESSION.load(Ordering::SeqCst) {
                        let selection = {
                            let state = SELECTION_STATE.lock().unwrap();
                            state
                                .preset_idx
                                .map(|preset_idx| (preset_idx, state.generation))
                        };
                        if let Some((p_idx, generation)) = selection
                            && SELECTION_LIFECYCLE.is_current(generation)
                        {
                            let mut hotkey_name =
                                crate::overlay::continuous_mode::get_hotkey_name();
                            if hotkey_name.is_empty() {
                                hotkey_name =
                                    crate::overlay::continuous_mode::get_latest_hotkey_name();
                            }

                            let p_name = {
                                if let Ok(app) = APP.lock() {
                                    app.config
                                        .presets
                                        .get(p_idx)
                                        .map(|p| p.id.clone())
                                        .unwrap_or_default()
                                } else {
                                    "Preset".to_string()
                                }
                            };

                            if p_name != "preset_text_select_master" {
                                crate::log_info!(
                                    "[Badge] Early trigger activating global continuous mode for preset {}",
                                    p_idx
                                );
                                crate::overlay::continuous_mode::activate(
                                    p_idx,
                                    hotkey_name.clone(),
                                );
                                crate::overlay::continuous_mode::show_activation_notification(
                                    &p_name,
                                    &hotkey_name,
                                );
                                CONTINUOUS_ACTIVATED_THIS_SESSION.store(true, Ordering::SeqCst);
                                super::update_badge_for_continuous_mode();
                                super::post_text_selection_show(hwnd, generation);
                            }
                        }
                    }
                }

                // Drag-select follows the primary (logical left) button.
                let lbutton_down =
                    crate::overlay::utils::mouse_buttons::is_logical_button_down(VK_LBUTTON);

                let mut selection_for_thread = None;

                let text_badge_active = TEXT_BADGE_VISIBLE.load(Ordering::SeqCst);
                let lang = {
                    if let Ok(app) = APP.try_lock() {
                        app.config.ui_language.clone()
                    } else {
                        "en".to_string()
                    }
                };

                let update_js = if text_badge_active {
                    let mut state = SELECTION_STATE.lock().unwrap();

                    if !state.is_selecting && lbutton_down {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let hwnd_under_mouse = WindowFromPoint(pt);
                        let mut pid: u32 = 0;
                        GetWindowThreadProcessId(hwnd_under_mouse, Some(&mut pid));
                        let our_pid = std::process::id();

                        let over_result_window =
                            crate::overlay::result::scene_compositor::is_point_over_result_window(
                                pt.x, pt.y,
                            );

                        if pid != our_pid && !over_result_window {
                            state.is_selecting = true;
                            MOUSE_START_X.store(pt.x, Ordering::SeqCst);
                            MOUSE_START_Y.store(pt.y, Ordering::SeqCst);
                        }
                    } else if state.is_selecting && !lbutton_down && !state.is_processing {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let start_x = MOUSE_START_X.load(Ordering::SeqCst);
                        let start_y = MOUSE_START_Y.load(Ordering::SeqCst);
                        let dx = (pt.x - start_x).abs();
                        let dy = (pt.y - start_y).abs();
                        let distance = dx + dy;

                        let is_canvas_dragging =
                            crate::overlay::result::scene_compositor::is_dragging();

                        let hwnd_under_mouse = WindowFromPoint(pt);
                        let mut release_pid: u32 = 0;
                        GetWindowThreadProcessId(hwnd_under_mouse, Some(&mut release_pid));
                        let our_pid = std::process::id();
                        let released_on_our_ui = release_pid == our_pid;

                        if distance >= 10 && !released_on_our_ui && !is_canvas_dragging {
                            if let Some(preset_idx) = state.preset_idx
                                && SELECTION_LIFECYCLE.is_current(state.generation)
                            {
                                state.is_processing = true;
                                selection_for_thread = Some((preset_idx, state.generation));
                            } else {
                                state.is_selecting = false;
                            }
                        } else {
                            state.is_selecting = false;
                        }
                    }

                    if state.is_selecting != last_sent_is_selecting {
                        last_sent_is_selecting = state.is_selecting;
                        let new_text: String = if state.is_selecting {
                            match lang.as_str() {
                                "vi" => "Thả chuột để xử lý",
                                "ko" => "처리를 위해 마우스를 놓으세요",
                                _ => "Release to process",
                            }
                            .to_string()
                        } else {
                            let is_continuous = crate::overlay::continuous_mode::is_active();
                            get_localized_badge_text(&lang, is_continuous)
                        };

                        Some((state.is_selecting, new_text))
                    } else {
                        None
                    }
                } else {
                    None
                };

                if let Some((selecting, text)) = update_js {
                    crate::overlay::status_compositor::selection_update(selecting, text);
                }

                if let Some((preset_idx, generation)) = selection_for_thread {
                    let hwnd_val = hwnd.0 as usize;
                    worker::spawn_worker_thread(hwnd_val, preset_idx, generation);
                }

                // Wait for the next poll while still servicing the keyboard hook.
                let next_poll = std::time::Instant::now() + POLL_INTERVAL;
                if !message_pump::pump_until(next_poll) {
                    break;
                }
            }
        }

        // Cleanup
        {
            let mut state = SELECTION_STATE.lock().unwrap();
            if !state.hook_handle.is_invalid() {
                let _ = UnhookWindowsHookEx(state.hook_handle);
                state.hook_handle = HHOOK::default();
            }
        }
    }
}
