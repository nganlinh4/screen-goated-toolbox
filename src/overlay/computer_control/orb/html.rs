//! The page: the orb (`orb.html`, shared with Android) plus the Windows stage
//! (`../stage/page`), the app font served by the local font server, and the
//! Material Symbols slots filled from the downloaded catalog (`glyphs.rs`).

/// Build the orb HTML to load into the overlay WebView.
pub(super) fn generate_orb_html() -> String {
    let font_css = crate::overlay::html_components::font_manager::get_font_css();
    let lang = crate::APP
        .lock()
        .ok()
        .map(|a| a.config.ui_language.clone())
        .unwrap_or_default();
    // Only a hint — typing itself works in EVERY language (the input has real keyboard focus, so the
    // OS IME composes Korean / Vietnamese / etc.). Localise the hint for the three UI languages.
    let placeholder = match lang.as_str() {
        "ko" => "명령 입력…",
        "vi" => "Nhập lệnh…",
        _ => "Type a command…",
    };
    render_page(&font_css, placeholder)
}

fn render_page(font_css: &str, placeholder: &str) -> String {
    let mut html = crate::compressed_assets::orb_template();
    for (slot, value) in [
        ("/*CMD_PLACEHOLDER*/", placeholder),
        ("/*FONT_CSS*/", font_css),
    ] {
        let offset = html.find(slot).expect("orb template slot");
        html.replace_range(offset..offset + slot.len(), value);
    }
    html
}

#[cfg(test)]
mod tests {
    #[test]
    fn packed_page_keeps_the_downloaded_icons_stage_and_runtime_slots() {
        let source = super::super::static_page::assemble();
        for slot in ["/*CMD_PLACEHOLDER*/", "/*FONT_CSS*/"] {
            assert_eq!(source.matches(slot).count(), 1);
        }
        for slot in ["<!--STAGE-->", "/*STAGE_CSS*/", "<!--sgt-material-symbol:"] {
            assert!(!source.contains(slot));
        }
        assert_eq!(
            super::render_page("body { color: inherit; }", "⌨…"),
            source
                .replace("/*FONT_CSS*/", "body { color: inherit; }")
                .replace("/*CMD_PLACEHOLDER*/", "⌨…")
        );
    }
}
