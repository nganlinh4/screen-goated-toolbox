//! Assemble immutable page assets once when compiling the Windows host.
#[path = "glyphs.rs"]
mod glyphs;

const STAGE_CSS: &str = include_str!("../stage/page/stage.css");
const STAGE_SCRIPTS: [&str; 5] = [
    include_str!("../stage/page/stage.js"),
    include_str!("../stage/page/ink.js"),
    include_str!("../stage/page/notes.js"),
    include_str!("../stage/page/canvas.js"),
    include_str!("../stage/page/around.js"),
];

pub(super) fn assemble() -> String {
    let page = include_str!("orb.html")
        .replace("/*STAGE_CSS*/", STAGE_CSS)
        .replace("<!--STAGE-->", &stage_scripts());
    glyphs::fill_glyph_slots(&page)
}

fn stage_scripts() -> String {
    let icons = glyphs::stage_icons();
    let scripts = STAGE_SCRIPTS.map(|script| format!("<script>\n{script}</script>\n"));
    format!(
        "<script type=\"application/json\" id=\"stage-icons\">{icons}</script>\n{}",
        scripts.concat()
    )
}
