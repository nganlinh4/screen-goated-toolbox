//! The alternate provider for one request the selected provider could not
//! translate. It never changes the user's selection.

use std::sync::atomic::AtomicBool;

use windows::Win32::Foundation::HWND;

use super::providers::{TranslationKeys, translate_with_provider};
use super::{
    apply_translation_update, fallback_model_if_current, options_are_current,
    translation_request_is_current,
};
use crate::APP;
use crate::api::realtime_audio::state::{SharedRealtimeState, TranslationRequest};
use crate::user_failure::UserFailure;

pub(super) struct FallbackTranslationRequest<'a> {
    pub request: &'a TranslationRequest,
    pub target_language: &'a str,
    pub current_model: &'a str,
    pub keys: &'a TranslationKeys,
    pub history_entries: &'a [(String, String)],
    pub text_chain: &'a [String],
    pub config: &'a crate::config::Config,
    pub translation_hwnd: HWND,
    pub state: &'a SharedRealtimeState,
    pub session_id: u64,
    pub stop_signal: &'a AtomicBool,
    pub translation_revision: u64,
    pub options_revision: u64,
}

pub(super) enum FallbackOutcome {
    Applied,
    /// The request is still current and untranslated; the alternate's cause,
    /// if it failed rather than answering with a patch state rejected.
    Failed(Option<UserFailure>),
    /// The session, options, selection or source moved on: not a failure.
    Retired,
}

impl FallbackTranslationRequest<'_> {
    /// The alternate provider while this request is still the current work
    /// of the user's unchanged selection; `None` once it is retired.
    pub fn current_alternate(&self) -> Option<&'static str> {
        let mut alternate = None;
        crate::overlay::realtime_webview::state::publish_if_current(
            self.session_id,
            self.stop_signal,
            || {
                if !options_are_current(self.options_revision) {
                    return;
                }
                let app = APP.lock().unwrap();
                if self.state.lock().is_ok_and(|s| {
                    translation_request_is_current(&s, self.request, self.translation_revision)
                }) {
                    alternate = fallback_model_if_current(
                        self.current_model,
                        &app.config.realtime_translation_model,
                    );
                }
            },
        );
        alternate
    }

    pub fn run(&self) -> FallbackOutcome {
        let Some(alternate) = self.current_alternate() else {
            return FallbackOutcome::Retired;
        };
        let translated = translate_with_provider(
            alternate,
            self.keys,
            self.request,
            self.target_language,
            self.history_entries,
            self.text_chain,
            self.config,
        );
        let cause = match translated {
            Ok(result) => {
                if apply_translation_update(
                    self.state,
                    self.translation_hwnd,
                    self.request,
                    &result,
                    self.session_id,
                    self.stop_signal,
                    self.translation_revision,
                    self.options_revision,
                    &crate::overlay::realtime_webview::state::TRANSLATION_OPTIONS_REVISION,
                ) {
                    return FallbackOutcome::Applied;
                }
                None
            }
            Err(cause) => Some(cause),
        };
        match self.current_alternate() {
            Some(_) => FallbackOutcome::Failed(cause),
            None => FallbackOutcome::Retired,
        }
    }
}
