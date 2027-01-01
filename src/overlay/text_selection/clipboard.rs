// --- TEXT SELECTION CLIPBOARD & PROCESSING ---
// Selection capture, text processing, and keyboard hook.

use super::copy_probe::{CopyOutcome, CopyTiming, copy_selection};
use super::state::*;
use crate::APP;
use std::sync::atomic::Ordering;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Process selected text with the given preset
pub fn process_selected_text(
    preset_idx: usize,
    clipboard_text: String,
    destination: crate::overlay::process::chain::AutoPasteDestination,
) {
    unsafe {
        let is_master = {
            let Ok(app) = APP.lock() else {
                crate::log_info!("[TextSelection] App state unavailable while resolving preset");
                return;
            };
            let Some(preset) = app.config.presets.get(preset_idx) else {
                crate::log_info!(
                    "[TextSelection] Ignoring unavailable preset index {} (preset_count={})",
                    preset_idx,
                    app.config.presets.len()
                );
                return;
            };
            preset.is_master
        };

        let final_preset_idx = if is_master {
            let mut cursor_pos = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut cursor_pos);
            let selected =
                crate::overlay::preset_wheel::show_preset_wheel("text", Some("select"), cursor_pos);
            if let Some(idx) = selected {
                idx
            } else {
                return;
            }
        } else {
            preset_idx
        };

        let (config, mut preset) = {
            let Ok(mut app) = APP.lock() else {
                crate::log_info!("[TextSelection] App state unavailable while starting preset");
                return;
            };
            let Some(preset) = app.config.presets.get(final_preset_idx).cloned() else {
                crate::log_info!(
                    "[TextSelection] Ignoring unavailable resolved preset index {} (preset_count={})",
                    final_preset_idx,
                    app.config.presets.len()
                );
                return;
            };
            app.config.active_preset_idx = final_preset_idx;
            (app.config.clone(), preset)
        };

        preset.text_input_mode = "select".to_string();

        let (cursor, area) = crate::overlay::display_placement::cursor_work_area();
        let scale = crate::overlay::display_placement::scale_at_point(cursor);
        let (width, height) = area.physical_size(700.0, 300.0, scale);
        let center_rect = area.centered(width, height);
        let localized_name =
            crate::gui::settings_ui::get_localized_preset_name(&preset.id, &config.ui_language);
        let cancel_hotkey = preset
            .hotkeys
            .first()
            .map(|h| h.display_name())
            .unwrap_or_default();

        crate::overlay::process::start_text_processing(
            clipboard_text,
            center_rect,
            config,
            preset,
            localized_name,
            cancel_hotkey,
            destination,
        );
    }
}

/// Try to process already-selected text instantly
pub fn try_instant_process(preset_idx: usize) -> bool {
    // TIME-BASED DEBOUNCE: If we processed via instant process recently, skip
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let last_time = LAST_INSTANT_PROCESS_TIME.load(Ordering::SeqCst);
    if last_time > 0 && now - last_time < 2000 {
        return false;
    }

    // Set processing flag early to block other threads
    let _guard = {
        let mut state = SELECTION_STATE.lock().unwrap();
        if state.is_processing {
            return false;
        }
        state.is_processing = true;
        ProcessingGuard
    };

    // Update timestamp now that we're committed to processing
    LAST_INSTANT_PROCESS_TIME.store(now, Ordering::SeqCst);
    let destination = crate::overlay::process::chain::AutoPasteDestination::capture_foreground();

    // Let the target finish handling the hotkey's own key events first.
    std::thread::sleep(Duration::from_millis(30));
    let copied = copy_selection(
        CopyTiming {
            key_gap: Duration::from_millis(15),
            poll_interval: Duration::from_millis(5),
            polls: 24,
        },
        || false,
    );
    let CopyOutcome::Copied(clipboard_text) = copied else {
        return false;
    };

    // HIDE BADGE BEFORE PROCESSING
    super::cancel_selection();

    // CONTINUOUS MODE SUPPORT for instant process
    let mut final_preset_idx = preset_idx;
    if !crate::overlay::continuous_mode::is_active() {
        let heartbeat_held = crate::overlay::continuous_mode::was_triggered_recently(1500);
        let physically_held = crate::overlay::continuous_mode::are_modifiers_still_held();

        if heartbeat_held && physically_held {
            let persistent_name = crate::overlay::continuous_mode::get_hotkey_name();
            let latest_name = crate::overlay::continuous_mode::get_latest_hotkey_name();
            crate::log_info!(
                "[TextSelection] Hotkey Resolution - Persistent: '{}', Latest: '{}'",
                persistent_name,
                latest_name
            );

            let mut hotkey_name = persistent_name;
            if hotkey_name.is_empty() {
                hotkey_name = latest_name;
            }
            let preset_name = {
                if let Ok(app) = APP.lock() {
                    app.config
                        .presets
                        .get(preset_idx)
                        .map(|p| p.id.clone())
                        .unwrap_or_default()
                } else {
                    "Preset".to_string()
                }
            };

            // Disable continuous mode for Master Preset
            if preset_name != "preset_text_select_master" {
                crate::overlay::continuous_mode::activate(preset_idx, hotkey_name.clone());
                crate::overlay::continuous_mode::show_activation_notification(
                    &preset_name,
                    &hotkey_name,
                );
                super::update_badge_for_continuous_mode();
            }
        }
    }

    // Continuous mode retrigger
    if crate::overlay::continuous_mode::is_active() {
        let current_idx = crate::overlay::continuous_mode::get_preset_idx();
        if current_idx == preset_idx {
            final_preset_idx = current_idx;
            crate::bg_thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(150));
                if crate::overlay::continuous_mode::is_active() {
                    super::show_text_selection_tag(current_idx);
                }
            });
        }
    }

    process_selected_text(final_preset_idx, clipboard_text, destination);
    true
}

/// Keyboard hook procedure for ESC and hotkey tracking
pub unsafe extern "system" fn keyboard_hook_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::win_raii::ffi_guard(
        || unsafe { CallNextHookEx(None, code, wparam, lparam) },
        || unsafe { keyboard_hook_proc_inner(code, wparam, lparam) },
    )
}

unsafe fn keyboard_hook_proc_inner(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let kbd_struct = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if wparam.0 == WM_KEYDOWN as usize || wparam.0 == WM_SYSKEYDOWN as usize {
                // ESC always exits continuous mode
                if kbd_struct.vkCode == VK_ESCAPE.0 as u32 {
                    // If image_continuous_mode is active, let its own hook handle ESC
                    // (it may cancel a drag instead of fully exiting)
                    if crate::overlay::image_continuous_mode::is_active() {
                        return CallNextHookEx(None, code, wparam, lparam);
                    }
                    crate::overlay::continuous_mode::deactivate();
                    super::cancel_selection();
                    TAG_ABORT_SIGNAL.store(true, Ordering::SeqCst);
                    return LRESULT(1);
                }
                // Track trigger key held state
                let trigger = TRIGGER_VK_CODE.load(Ordering::SeqCst);
                if trigger != 0 && kbd_struct.vkCode == trigger {
                    IS_HOTKEY_HELD.store(true, Ordering::SeqCst);
                }
            } else if (wparam.0 == WM_KEYUP as usize || wparam.0 == WM_SYSKEYUP as usize)
                && kbd_struct.vkCode == TRIGGER_VK_CODE.load(Ordering::SeqCst)
            {
                IS_HOTKEY_HELD.store(false, Ordering::SeqCst);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}
