//! The page: the orb (`orb.html`, shared with Android) plus the Windows stage
//! (`../stage/page`), the app font served by the local font server, and the
//! Material Symbols slots filled from the downloaded catalog (`glyphs.rs`).

const STAGE_CSS: &str = include_str!("../stage/page/stage.css");
const STAGE_SCRIPTS: [&str; 5] = [
    include_str!("../stage/page/stage.js"),
    include_str!("../stage/page/ink.js"),
    include_str!("../stage/page/notes.js"),
    include_str!("../stage/page/canvas.js"),
    include_str!("../stage/page/around.js"),
];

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
    let html = include_str!("orb.html")
        .replace("/*FONT_CSS*/", &font_css)
        .replace("/*STAGE_CSS*/", STAGE_CSS)
        .replace("<!--STAGE-->", &stage_scripts())
        .replace("/*CMD_PLACEHOLDER*/", placeholder);
    super::glyphs::fill_glyph_slots(&html)
}

/// The scripts of the stage, after the icons their buttons use.
fn stage_scripts() -> String {
    let icons = super::glyphs::stage_icons();
    let scripts = STAGE_SCRIPTS.map(|script| format!("<script>\n{script}</script>\n"));
    format!(
        "<script type=\"application/json\" id=\"stage-icons\">{icons}</script>\n{}",
        scripts.concat()
    )
}
