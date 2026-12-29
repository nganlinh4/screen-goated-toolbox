use std::sync::{Arc, OnceLock};

use base64::Engine as _;

static FONT_DATA_URL: OnceLock<String> = OnceLock::new();

pub(super) fn bytes() -> Option<Arc<[u8]>> {
    crate::ui_assets::web_font_bytes()
}

pub(crate) fn face_css(source: &str) -> String {
    format!(
        "@font-face{{font-family:'Google Sans Flex';font-style:normal;\
         font-weight:100 1000;font-stretch:25% 151%;font-display:block;\
         src:url('{source}') format('woff2')}}"
    )
}

pub(crate) fn isolated_face_css() -> String {
    if let Some(url) = FONT_DATA_URL.get() {
        return face_css(url.as_str());
    }
    let Some(bytes) = bytes() else {
        return String::new();
    };
    let url = FONT_DATA_URL.get_or_init(|| data_url(&bytes));
    face_css(url.as_str())
}

fn data_url(bytes: &[u8]) -> String {
    format!(
        "data:font/woff2;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_cards_embed_one_variable_face_for_the_full_axis_range() {
        let css = isolated_face_css();
        assert_eq!(css.matches("data:font/woff2;base64,").count(), 1);
        assert!(css.contains("font-weight:100 1000"));
        assert!(css.contains("font-stretch:25% 151%"));
        assert_eq!(
            bytes().as_deref(),
            crate::ui_assets::web_font_bytes().as_deref()
        );
    }
}
