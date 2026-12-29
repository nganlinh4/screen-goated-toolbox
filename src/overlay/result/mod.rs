mod event_handler;
pub(crate) mod latency;
pub mod layout;
pub mod markdown_view;
mod raw_webview;
mod refine;
mod refine_session;
mod restore;
pub mod scene_compositor;
pub(crate) mod smoke;
mod spoken_text;
pub mod state;
mod window;

pub use refine::{trigger_edit, trigger_refine_cancel, trigger_refine_submit};
pub(crate) use spoken_text::spoken_text;
pub use state::{
    ChainCancelToken, RefineContext, ResultControlOptions, ResultPresentation,
    SourceReplacementRegion, WINDOW_STATES, WindowType, close_chain_windows, link_windows,
};
pub use window::{
    ResultWindowParams, TextOnlyResultOptions, create_result_window, get_chain_color,
    update_window_text,
};
pub(crate) use window::{
    configure_deferred_text_only_result_window, configure_text_only_result_window,
    create_deferred_result_window_shell, create_result_window_shell, initialize_result_window,
};

pub(crate) fn subtle_outline_color(is_dark: bool) -> &'static str {
    if is_dark {
        "rgba(255, 255, 255, 0.1)"
    } else {
        "rgba(0, 0, 0, 0.08)"
    }
}

pub fn update_theme(is_dark: bool) {
    scene_compositor::update_theme(is_dark);
}

/// Publish the resolved request identity, independently of the preset selection.
pub(crate) fn update_model(hwnd: HWND, model: &str, name: &str, provider: &str) {
    let changed = {
        let mut states = WINDOW_STATES.lock().unwrap();
        let Some(state) = states.get_mut(&(hwnd.0 as isize)) else {
            return;
        };
        if state.model_id == model && state.model_name == name && state.provider == provider {
            false
        } else {
            state.model_id = model.to_string();
            state.model_name = name.to_string();
            state.provider = provider.to_string();
            true
        }
    };
    if changed {
        scene_compositor::sync_controls(hwnd);
    }
}

pub fn raise_window(hwnd: HWND) {
    raw_webview::raise_window(hwnd);
    scene_compositor::raise_window(hwnd);
}

// Result-control actions routed back from the compositor process.
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindow, PostMessageW, SW_HIDE, ShowWindow, WM_CLOSE,
};

pub(crate) fn active_refine_session() -> anyhow::Result<Option<(crate::win_types::SendHwnd, u64)>> {
    let states = WINDOW_STATES
        .try_lock()
        .map_err(|_| anyhow::anyhow!("The refine destination is unavailable"))?;
    unique_refine_session(states.iter().filter_map(|(hwnd, state)| {
        state.refine_session.edit_id().map(|id| {
            (
                crate::win_types::SendHwnd(HWND(*hwnd as *mut std::ffi::c_void)),
                id,
            )
        })
    }))
}

fn unique_refine_session(
    mut sessions: impl Iterator<Item = (crate::win_types::SendHwnd, u64)>,
) -> anyhow::Result<Option<(crate::win_types::SendHwnd, u64)>> {
    let first = sessions.next();
    anyhow::ensure!(
        sessions.next().is_none(),
        "The refine destination is ambiguous"
    );
    Ok(first)
}

pub(crate) fn insert_refine_text_for_session(hwnd: HWND, session: u64, text: &str) {
    let session_matches = {
        let states = WINDOW_STATES.lock().unwrap();
        states
            .get(&(hwnd.0 as isize))
            .and_then(|state| state.refine_session.edit_id())
            == Some(session)
    };
    if session_matches {
        scene_compositor::set_refine_text(hwnd, session, text, true);
    }
}

pub(crate) fn is_current_refine_session(hwnd: HWND, session: u64) -> bool {
    WINDOW_STATES
        .lock()
        .unwrap()
        .get(&(hwnd.0 as isize))
        .is_some_and(|state| state.refine_session.edit_id() == Some(session))
}

pub(crate) fn replace_refine_text_for_session(hwnd: HWND, session: u64, text: &str) {
    let changed = WINDOW_STATES
        .lock()
        .unwrap()
        .get_mut(&(hwnd.0 as isize))
        .is_some_and(|state| {
            state.refine_session.edit_id() == Some(session) && state.refine_session.set_draft(text)
        });
    if changed {
        scene_compositor::set_refine_text(hwnd, session, text, false);
    }
}

// Helper to update refine text
pub fn set_refine_text(hwnd: HWND, text: &str, is_insert: bool) {
    // An overwrite is already complete; insertion is resolved against the live DOM caret
    // and returns through the typed draft update event.
    let session = {
        let mut states = WINDOW_STATES.lock().unwrap();
        states.get_mut(&(hwnd.0 as isize)).and_then(|state| {
            let session = state.refine_session.edit_id()?;
            if !is_insert {
                state.refine_session.set_draft(text);
            }
            Some(session)
        })
    };
    if let Some(session) = session {
        scene_compositor::set_refine_text(hwnd, session, text, is_insert);
    }
}

/// Trigger copy action on a result window
pub fn trigger_copy(hwnd: HWND) {
    let hwnd_key = hwnd.0 as isize;

    let (text, group_actions) = control_action_text(hwnd);

    if !text.is_empty() {
        crate::overlay::utils::copy_to_clipboard(&text, hwnd);
        if group_actions {
            crate::overlay::auto_copy_badge::show_auto_copy_badge_text(&text);
        }

        // Set copy success flag
        {
            let mut states = WINDOW_STATES.lock().unwrap();
            if let Some(state) = states.get_mut(&hwnd_key) {
                state.copy_success = true;
            }
        }

        // Update canvas to show success state
        scene_compositor::sync_controls(hwnd);

        // Reset success flag after delay
        let hwnd_val = hwnd.0 as usize;
        crate::bg_thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            {
                let mut states = WINDOW_STATES.lock().unwrap();
                if let Some(state) = states.get_mut(&(hwnd_val as isize)) {
                    state.copy_success = false;
                }
            }
            // Update canvas after dropping lock
            let hwnd = HWND(hwnd_val as *mut std::ffi::c_void);
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    scene_compositor::sync_controls(hwnd);
                }
            }
        });
    }
}

/// Trigger undo action on a result window
pub fn trigger_undo(hwnd: HWND) {
    let hwnd_key = hwnd.0 as isize;

    let prev_text = {
        let mut states = WINDOW_STATES.lock().unwrap();
        if let Some(state) = states.get_mut(&hwnd_key) {
            if let Some(last) = state.text_history.pop() {
                let current = state.full_text.clone();
                state.redo_history.push(current);
                state.full_text = last.clone();
                Some(last)
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some(txt) = prev_text {
        // Update window text
        let wide_text = crate::overlay::utils::to_wstring(&txt);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(
                hwnd,
                windows::core::PCWSTR(wide_text.as_ptr()),
            );
        }

        scene_compositor::sync_window(hwnd, unsafe {
            windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
        });
        raw_webview::request_sync(hwnd);

        // Update canvas
        scene_compositor::sync_controls(hwnd);
    }
}

/// Trigger redo action on a result window
pub fn trigger_redo(hwnd: HWND) {
    let hwnd_key = hwnd.0 as isize;

    let next_text = {
        let mut states = WINDOW_STATES.lock().unwrap();
        if let Some(state) = states.get_mut(&hwnd_key) {
            if let Some(redo) = state.redo_history.pop() {
                let current = state.full_text.clone();
                state.text_history.push(current);
                state.full_text = redo.clone();
                Some(redo)
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some(txt) = next_text {
        let wide_text = crate::overlay::utils::to_wstring(&txt);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(
                hwnd,
                windows::core::PCWSTR(wide_text.as_ptr()),
            );
        }

        scene_compositor::sync_window(hwnd, unsafe {
            windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
        });
        raw_webview::request_sync(hwnd);

        scene_compositor::sync_controls(hwnd);
    }
}

/// Trigger speaker/TTS
pub fn trigger_speaker(hwnd: HWND) {
    let hwnd_key = hwnd.0 as isize;
    crate::log_info!("[TTS] trigger_speaker called for hwnd: {}", hwnd_key);

    let (full_text, _) = control_action_text(hwnd);
    let (current_tts_id, is_loading, state_exists) = {
        let states = WINDOW_STATES.lock().unwrap();
        if let Some(s) = states.get(&hwnd_key) {
            (s.tts_request_id, s.tts_loading, true)
        } else {
            (0, false, false)
        }
    };

    if !state_exists {
        crate::log_info!(
            "[TTS] ERROR: Window state not found for hwnd: {} - window may have been closed",
            hwnd_key
        );
        return;
    }

    if is_loading {
        crate::log_info!(
            "[TTS] Ignoring click - already loading (tts_request_id: {})",
            current_tts_id
        );
        return;
    }

    if current_tts_id != 0 && crate::api::tts::TTS_MANAGER.is_speaking(current_tts_id) {
        // Stop speaking
        crate::log_info!(
            "[TTS] Stopping current speech (request_id: {})",
            current_tts_id
        );
        crate::api::tts::TTS_MANAGER.stop_if_active(current_tts_id);
        {
            let mut states = WINDOW_STATES.lock().unwrap();
            if let Some(state) = states
                .get_mut(&hwnd_key)
                .filter(|state| state.tts_request_id == current_tts_id)
            {
                state.tts_request_id = 0;
                state.tts_loading = false;
            }
        }
    } else if !full_text.is_empty() {
        // Start speaking
        crate::log_info!(
            "[TTS] Starting speech - text length: {} chars",
            full_text.len()
        );
        let request_id = crate::api::tts::TTS_MANAGER.speak(&spoken_text(&full_text), hwnd_key);
        crate::log_info!(
            "[TTS] TTS_MANAGER.speak returned request_id: {}",
            request_id
        );
    } else {
        crate::log_info!("[TTS] ERROR: full_text is empty - nothing to speak");
    }

    scene_compositor::sync_controls(hwnd);
}

pub(crate) fn control_action_text(hwnd: HWND) -> (String, bool) {
    let hwnd_key = hwnd.0 as isize;
    let group_actions = WINDOW_STATES
        .lock()
        .unwrap()
        .get(&hwnd_key)
        .and_then(|state| state.control_options.as_ref())
        .is_some_and(|options| options.group_actions);
    if !group_actions {
        let text = WINDOW_STATES
            .lock()
            .unwrap()
            .get(&hwnd_key)
            .map(|state| state.full_text.clone())
            .unwrap_or_default();
        return (text, false);
    }

    let mut group = state::get_window_group(hwnd);
    group.sort_by_key(|(_, rect)| (rect.top, rect.left));
    let states = WINDOW_STATES.lock().unwrap();
    let text = group
        .into_iter()
        .filter_map(|(target, _)| states.get(&(target.0 as isize)))
        .map(|state| state.full_text.trim())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\r\n");
    (text, true)
}

/// Cumulative recent restore counts for the tray submenu (up to 5 batches).
pub fn recent_restore_option_counts() -> Vec<usize> {
    restore::recent_restore_option_counts()
}

/// Restore the newest `batch_count` closed batches as one operation.
pub fn restore_recent(batch_count: usize) -> bool {
    restore::restore_recent(batch_count)
}

/// Trigger close for a single window and record it for tray restore.
pub fn trigger_close_window(hwnd: HWND) {
    restore::remember_last_closed(&[hwnd]);
    request_close_targets(&[hwnd]);
}

/// Trigger close for the window group containing `hwnd` (linked chain BFS).
/// Signals each window's cancellation token to stop streaming, then posts WM_CLOSE.
pub fn trigger_close_group(hwnd: HWND) {
    let group = state::get_window_group(hwnd);
    let group_hwnds: Vec<HWND> = group.iter().map(|(h, _)| *h).collect();

    restore::remember_last_closed(&group_hwnds);

    // Snapshot tokens before cancelling: admitted effects can acquire WINDOW_STATES.
    let tokens: Vec<_> = {
        let states = WINDOW_STATES.lock().unwrap();
        group
            .iter()
            .filter_map(|(h, _)| states.get(&(h.0 as isize)))
            .filter_map(|state| state.cancellation_token.clone())
            .collect()
    };
    for token in tokens {
        token.cancel();
    }

    request_close_targets(&group_hwnds);
}

/// Trigger close all windows on screen.
/// Signals all cancellation tokens to stop streaming, then posts WM_CLOSE to each window.
pub fn trigger_close_all() {
    let (targets, tokens): (Vec<HWND>, Vec<_>) = {
        let states = WINDOW_STATES.lock().unwrap();
        let targets = states
            .keys()
            .map(|&k| HWND(k as *mut std::ffi::c_void))
            .collect();
        let tokens = states
            .values()
            .filter_map(|state| state.cancellation_token.clone())
            .collect();
        (targets, tokens)
    };
    for token in tokens {
        token.cancel();
    }

    restore::remember_last_closed(&targets);

    request_close_targets(&targets);
}

fn request_close_targets(targets: &[HWND]) {
    for &hwnd in targets {
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
                scene_compositor::remove_window(hwnd);
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(test)]
mod destination_tests {
    use super::unique_refine_session;
    use crate::win_types::SendHwnd;
    use windows::Win32::Foundation::HWND;

    #[test]
    fn refine_destination_requires_one_exact_edit_session() {
        assert!(unique_refine_session(std::iter::empty()).unwrap().is_none());
        let first = (SendHwnd(HWND(17_usize as *mut std::ffi::c_void)), 23);
        let second = (SendHwnd(HWND(19_usize as *mut std::ffi::c_void)), 29);
        let (window, session) = unique_refine_session([first].into_iter()).unwrap().unwrap();
        assert_eq!(window.as_isize(), first.0.as_isize());
        assert_eq!(session, first.1);
        assert!(unique_refine_session([first, second].into_iter()).is_err());
        assert!(unique_refine_session([second, first].into_iter()).is_err());
    }
}
