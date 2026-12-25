//! Display names of the built-in presets in every UI language. The names
//! themselves are in `catalog/presets.json`.

use crate::config::preset::defaults::preset_name;

/// The name a preset shows in the UI: its translation when it is built in,
/// otherwise its id made readable.
pub fn get_localized_preset_name(preset_id: &str, lang_code: &str) -> String {
    match preset_name(preset_id, lang_code) {
        Some(name) => name.to_string(),
        None => preset_id
            .strip_prefix("preset_")
            .unwrap_or(preset_id)
            .replace('_', " "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_resolve_like_locale_text() {
        assert_eq!(
            get_localized_preset_name("preset_translate", "en"),
            "Translate region"
        );
        assert_eq!(
            get_localized_preset_name("preset_translate", "ko"),
            "영역 번역"
        );
        assert_eq!(
            get_localized_preset_name("preset_translate", "vi"),
            "Dịch vùng"
        );
        // Unknown UI languages fall back to English, as LocaleText does.
        assert_eq!(
            get_localized_preset_name("preset_translate", "fr"),
            "Translate region"
        );
        assert_eq!(
            get_localized_preset_name("preset_101_on_this", "ko"),
            "이것의 모든 것"
        );
        assert_eq!(
            get_localized_preset_name("preset_my_own_thing", "vi"),
            "my own thing"
        );
        assert_eq!(get_localized_preset_name("user-42", "ko"), "user-42");
    }
}
