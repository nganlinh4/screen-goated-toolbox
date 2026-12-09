use super::*;
use crate::overlay::process::chain::attempt_log::StepFailure;
use crate::user_failure::{FailureKind, UserFailure};

#[derive(Debug)]
pub(super) struct InvalidImage;

impl std::fmt::Display for InvalidImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Failed to load image")
    }
}

impl std::error::Error for InvalidImage {}

pub(super) fn decode_image(bytes: &[u8]) -> anyhow::Result<image::RgbaImage> {
    use anyhow::Context as _;
    Ok(crate::image_decode::load_from_memory(bytes)
        .context(InvalidImage)?
        .to_rgba8())
}

#[derive(Debug, PartialEq)]
enum StepBadge {
    Outcome,
    Failure,
}

/// Exactly one badge when the user would otherwise not see the failure (no
/// window for this step) or must act outside the window (a key in Settings).
fn step_badge(failure: &UserFailure, outcome: bool, has_window: bool) -> Option<StepBadge> {
    let credential = matches!(
        failure.kind,
        FailureKind::MissingKey | FailureKind::InvalidKey
    );
    match (outcome, has_window) {
        (true, false) => Some(StepBadge::Outcome),
        (false, false) => Some(StepBadge::Failure),
        (false, true) if credential => Some(StepBadge::Failure),
        _ => None,
    }
}

/// Handle the execution result (success or error). A failure shows in the
/// step's window; a step without a window, or a key the user must fix, also
/// gets one badge naming the preset.
pub(super) fn handle_execution_result(
    res: Result<String, StepFailure>,
    my_hwnd: Option<HWND>,
    window_shown: &Arc<Mutex<bool>>,
    config: &Config,
    preset_id: &str,
) -> Option<String> {
    match res {
        Ok(txt) => {
            if let Some(h) = my_hwnd {
                crate::overlay::result::latency::mark_window(h, "provider_first_output");
                {
                    let mut s = WINDOW_STATES.lock().unwrap();
                    if let Some(st) = s.get_mut(&(h.0 as isize)) {
                        st.is_refining = false;
                        st.is_streaming_active = false;
                    }
                }
                update_window_text(h, &txt);
                if claim_result_reveal(window_shown) {
                    unsafe {
                        let _ = ShowWindow(h, SW_SHOWNA);
                    }
                }
            }
            Some(txt)
        }
        Err(StepFailure { failure, error }) => {
            crate::log_info!("[Chain] step failed: {error:#}");
            let lang = &config.ui_language;
            let preset_name = crate::gui::settings_ui::get_localized_preset_name(preset_id, lang);
            let outcome = crate::overlay::utils::outcome_message(&error, lang);
            let has_outcome = outcome.is_some();
            let message = outcome.unwrap_or_else(|| {
                crate::overlay::utils::failure_message(&failure, lang, Some(&preset_name))
            });
            match step_badge(&failure, has_outcome, my_hwnd.is_some()) {
                Some(StepBadge::Outcome) => {
                    crate::overlay::auto_copy_badge::show_error_notification(&message)
                }
                Some(StepBadge::Failure) => {
                    crate::user_failure::notify(&failure, Some(&preset_name))
                }
                None => {}
            }
            if let Some(h) = my_hwnd {
                crate::overlay::result::latency::mark_window(h, "provider_first_output");
                // Show window if hidden (image blocks)
                {
                    let mut shown = window_shown.lock().unwrap();
                    if !*shown {
                        *shown = true;
                        unsafe {
                            let _ = ShowWindow(h, SW_SHOWNA);
                        }
                    }
                }
                {
                    let mut s = WINDOW_STATES.lock().unwrap();
                    if let Some(st) = s.get_mut(&(h.0 as isize)) {
                        st.is_refining = false;
                        st.is_streaming_active = false;
                    }
                }
                update_window_text(h, &message);
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_image_is_a_local_error_and_valid_image_decodes() {
        let err = decode_image(b"invalid image").unwrap_err();
        assert!(err.is::<InvalidImage>());
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(1, 1)
            .write_to(&mut encoded, image::ImageFormat::Png)
            .unwrap();
        let decoded = decode_image(encoded.get_ref()).unwrap();
        assert_eq!(decoded.dimensions(), (1, 1));
    }

    #[test]
    fn hidden_steps_and_key_problems_get_exactly_one_badge() {
        let other = StepFailure::new(InvalidImage.into(), "google", "Model").failure;
        let key = UserFailure::from_text("NO_API_KEY:groq");
        let quota = UserFailure::from_text("Gemini API HTTP 429 RESOURCE_EXHAUSTED: limit: 0");
        assert_eq!(step_badge(&other, false, false), Some(StepBadge::Failure));
        assert_eq!(step_badge(&quota, false, false), Some(StepBadge::Failure));
        assert_eq!(step_badge(&key, false, true), Some(StepBadge::Failure));
        assert_eq!(step_badge(&quota, false, true), None);
        assert_eq!(step_badge(&other, true, false), Some(StepBadge::Outcome));
        assert_eq!(step_badge(&other, true, true), None);
    }

    #[test]
    fn successful_steps_produce_a_value_for_continuation() {
        let shown = Arc::new(Mutex::new(false));
        let config = Config::default();
        assert_eq!(
            handle_execution_result(Ok("value".into()), None, &shown, &config, "preset").as_deref(),
            Some("value")
        );
    }
}
