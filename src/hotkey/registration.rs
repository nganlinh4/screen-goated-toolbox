//! One pass of global shortcut registration, and the notice for shortcuts
//! Windows refused. Each refused shortcut is announced once, not again on
//! every re-registration, until it registers or is changed.

use std::collections::BTreeSet;
use std::sync::Mutex;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey,
};

use super::{LIVE_TRANSLATE_HOTKEY_ID, SCREEN_TRANSLATE_SUBTITLE_HOTKEY_ID};
use crate::config::Hotkey;

/// `ERROR_HOTKEY_ALREADY_REGISTERED`: another app holds the combination.
const OS_ERROR_TAKEN: u32 = 1409;

/// Shortcuts (modifiers, key) refused by the latest pass.
static REFUSED: Mutex<BTreeSet<(u32, u32)>> = Mutex::new(BTreeSet::new());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HotkeyRegistrationGroup {
    Preset(usize),
    LiveTranslate,
    ScreenTranslate,
    ComputerControl,
    ScreenRecord,
    TranslationGummy,
}

impl HotkeyRegistrationGroup {
    fn log_name(self) -> String {
        match self {
            Self::Preset(index) => format!("preset[{index}]"),
            Self::LiveTranslate => "live_translate".to_string(),
            Self::ScreenTranslate => "screen_translate".to_string(),
            Self::ComputerControl => "computer_control".to_string(),
            Self::ScreenRecord => "screen_record".to_string(),
            Self::TranslationGummy => "translation_gummy".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HotkeyRegistrationFailure {
    group: HotkeyRegistrationGroup,
    registration_id: i32,
    combo: (u32, u32),
    hotkey_name: String,
    os_error: u32,
}

fn registration_outcome(
    group: HotkeyRegistrationGroup,
    registration_id: i32,
    hotkey: &Hotkey,
    os_error: Option<u32>,
) -> std::result::Result<(i32, (u32, u32)), HotkeyRegistrationFailure> {
    match os_error {
        None => Ok((registration_id, (hotkey.modifiers, hotkey.code))),
        Some(os_error) => Err(HotkeyRegistrationFailure {
            group,
            registration_id,
            combo: (hotkey.modifiers, hotkey.code),
            hotkey_name: hotkey.display_name(),
            os_error,
        }),
    }
}

/// The shortcuts one registration pass took and the ones it could not.
#[derive(Default)]
pub(super) struct RegistrationPass {
    registered_ids: Vec<i32>,
    registered: BTreeSet<(u32, u32)>,
    failures: Vec<HotkeyRegistrationFailure>,
}

impl RegistrationPass {
    pub(super) fn register(
        &mut self,
        hwnd: HWND,
        group: HotkeyRegistrationGroup,
        registration_id: i32,
        hotkey: &Hotkey,
    ) {
        let repeat_flag = if (SCREEN_TRANSLATE_SUBTITLE_HOTKEY_ID..LIVE_TRANSLATE_HOTKEY_ID)
            .contains(&registration_id)
        {
            MOD_NOREPEAT.0
        } else {
            0
        };
        let result = unsafe {
            RegisterHotKey(
                Some(hwnd),
                registration_id,
                HOT_KEY_MODIFIERS(hotkey.modifiers | repeat_flag),
                hotkey.code,
            )
        };
        let os_error = result
            .err()
            .map(|_| unsafe { windows::Win32::Foundation::GetLastError().0 });
        self.record(registration_outcome(
            group,
            registration_id,
            hotkey,
            os_error,
        ));
    }

    fn record(
        &mut self,
        outcome: std::result::Result<(i32, (u32, u32)), HotkeyRegistrationFailure>,
    ) {
        match outcome {
            Ok((id, combo)) => {
                self.registered_ids.push(id);
                self.registered.insert(combo);
            }
            Err(failure) => {
                crate::log_info!(
                    "[Hotkey] registration failed: group={} id={} key='{}' os_error={}",
                    failure.group.log_name(),
                    failure.registration_id,
                    failure.hotkey_name,
                    failure.os_error
                );
                self.failures.push(failure);
            }
        }
    }

    /// Ends the pass: returns the registered ids and the shortcuts to
    /// announce, those refused now that were not refused last time.
    pub(super) fn finish(self) -> (Vec<i32>, Vec<RefusedShortcut>) {
        let mut previous = REFUSED.lock().unwrap_or_else(|error| error.into_inner());
        let (ids, refused, notices) = self.settle(&previous);
        *previous = refused;
        (ids, notices)
    }

    fn settle(
        self,
        previous: &BTreeSet<(u32, u32)>,
    ) -> (Vec<i32>, BTreeSet<(u32, u32)>, Vec<RefusedShortcut>) {
        let mut refused = BTreeSet::new();
        let mut notices = Vec::new();
        for failure in self.failures {
            // The same combination bound twice inside the app is a settings
            // conflict the editor reports, not another app's shortcut.
            if self.registered.contains(&failure.combo) || !refused.insert(failure.combo) {
                continue;
            }
            if !previous.contains(&failure.combo) {
                notices.push(RefusedShortcut {
                    name: failure.hotkey_name,
                    taken: failure.os_error == OS_ERROR_TAKEN,
                });
            }
        }
        (self.registered_ids, refused, notices)
    }
}

/// A shortcut to tell the user about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RefusedShortcut {
    name: String,
    /// Another app already uses it (rather than Windows refusing it).
    taken: bool,
}

impl RefusedShortcut {
    pub(super) fn text(&self, lang: &str) -> (String, &'static str) {
        let text = crate::gui::locale::LocaleText::get(lang).preset_basics;
        let (title, hint) = if self.taken {
            (text.hotkey_taken_fmt, text.hotkey_taken_hint)
        } else {
            (text.hotkey_unavailable_fmt, text.hotkey_unavailable_hint)
        };
        (title.replace("{hotkey}", &self.name), hint)
    }

    pub(super) fn notify(&self, lang: &str) {
        let (title, hint) = self.text(lang);
        crate::overlay::auto_copy_badge::show_detailed_notification(
            &title,
            hint,
            crate::overlay::auto_copy_badge::NotificationType::Error,
        );
    }
}

#[cfg(test)]
#[path = "registration_tests.rs"]
mod tests;
