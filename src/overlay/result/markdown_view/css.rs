//! CSS styles for markdown view

/// Saved documents carry their font independently of the current app session.
pub fn get_export_font_style() -> String {
    let font_face = crate::overlay::result::scene_compositor::font::isolated_face_css();
    format!("<style>{font_face}</style>")
}

/// Font contract for isolated result cards rendered inside the singleton compositor.
/// Raw cards load on the compositor's isolated card origin, including this font resource.
pub fn get_compositor_font_style() -> String {
    let font_face = crate::overlay::result::scene_compositor::font::isolated_face_css();
    if font_face.is_empty() {
        return String::new();
    }
    format!(
        r#"<style>
        {font_face}
        html body, html body :not(.katex):not(.katex *) {{ font-family: 'Google Sans Flex' !important; }}
        html:not(.sgt-font-ready) body {{ visibility: hidden !important; }}
        </style>"#
    )
}

/// CSS styling for the markdown content
pub fn get_markdown_css() -> &'static str {
    sgt_templates::packed_str!(
        r#"
    :root {
        --bg: transparent;
    }
    * { box-sizing: border-box; }

    /* Animation definitions */
    @keyframes shimmer {
        0% { background-position: 100% 0; }
        100% { background-position: -100% 0; }
    }

    /* Appearing animation with blur dissolve - matches realtime overlay style */
    @keyframes content-appear {
        from {
            opacity: 0;
            filter: blur(8px);
            -webkit-backdrop-filter: blur(12px);
            backdrop-filter: blur(12px);
            transform: translateY(4px);
        }
        to {
            opacity: 1;
            filter: blur(0);
            -webkit-backdrop-filter: blur(0);
            backdrop-filter: blur(0);
            transform: translateY(0);
        }
    }

    body {
        font-family: 'Google Sans Flex';
        font-optical-sizing: auto;
        /* Weight and width split across properties so headings can set their own
           weight (via font-weight) while inheriting the fit algorithm's wdth
           (via font-stretch). font-variation-settings carries only slnt/ROND. */
        font-weight: 400;
        font-stretch: 90%;
        font-variation-settings: 'slnt' 0, 'ROND' 100;
        /* Default size 14px - JavaScript fit_font_to_window handles dynamic scaling for short content */
        font-size: 14px;
        line-height: 1.5; /* Reduced line height for compactness */
        background: var(--bg);
        /* Removed min-height: 100vh to enable proper overflow detection for font scaling */
        color: var(--text-color);
        margin: 0;
        padding: 0; /* Padding now handled by WebView edge margin */
        overflow-x: hidden;
        overflow-wrap: anywhere;
        word-break: normal;
        word-wrap: break-word;
        /* Appearing animation */
        animation: content-appear 0.35s cubic-bezier(0.2, 0, 0.2, 1) forwards;
    }

    body > *:first-child { margin-top: 0; }

    p, li, blockquote,
    h1, h2, h3, h4, h5, h6,
    td, th {
        max-width: 100%;
        overflow-wrap: anywhere;
        word-break: normal;
    }

    h1 {
        font-size: 1.8em;
        color: var(--primary);
        margin-top: 0;
        margin-bottom: 12px; /* Reduced from 16px */
        padding: 0px;
        backdrop-filter: blur(12px);
        -webkit-backdrop-filter: blur(12px);

        /* wght via font-weight, wdth inherits from body's font-stretch so the
           JS fit can stretch heading glyphs when vertical slack is available. */
        font-weight: 600;
        text-align: center;
        position: relative;
        overflow: visible;
    }

    h2 {
        font-size: 1.4em;
        color: var(--secondary);
        /* Removed border-bottom */
        padding-bottom: 4px;
        margin-top: 1.0em; /* Reduced from 1.2em */
        margin-bottom: 0.5em;
        font-weight: 550;
    }

    h3 {
        font-size: 1.2em;
        color: var(--h3-color);
        margin-top: 0.8em; /* Reduced from 1.0em */
        margin-bottom: 0.4em;
        font-weight: 500;
    }

    h4, h5, h6 {
        color: var(--h4-color);
        margin-top: 0.8em;
        margin-bottom: 0.4em;
        font-weight: 500;
    }

    /* Match Phase 0's target margin so new streaming chunks arrive with the
       correct vertical spacing instead of blinking from 0 → 0.15em on every
       fit. Phase 0's inline setting still wins for non-last blocks; :last-child
       keeps the trailing paragraph flush (matches clearLastMargin behavior). */
    p { margin: 0 0 0.15em; }
    p:last-child { margin-bottom: 0; }

    /* Interactive Word Styling - COLOR ONLY, preserves font scaling.
       Keep words inline so markdown identities that contain long tokens
       (URLs, inline code, command flags) participate in normal line wrapping. */
    .word {
        display: inline;
        max-width: 100%;
        overflow-wrap: anywhere;
        word-break: normal;
        transition: color 0.2s ease, text-shadow 0.2s ease;
        cursor: text;
    }

    /* 1. Center (Hovered) - Bright cyan + glow */
    .word:hover {
        color: var(--primary);
        text-shadow: 0 0 12px var(--shadow-color);
    }

    /* Neighbor emphasis must retain the card's own foreground color. A fixed
       light tint becomes unreadable on pale source-replacement surfaces. */
    .word:hover + .word {
        color: inherit;
        text-shadow: 0 0 6px var(--shadow-weak);
    }
    .word:has(+ .word:hover) {
        color: inherit;
        text-shadow: 0 0 6px var(--shadow-weak);
    }

    /* Secondary neighbors also inherit the local text/header color. */
    .word:hover + .word + .word {
        color: inherit;
    }
    .word:has(+ .word + .word:hover) {
        color: inherit;
    }

    /* Headers need specific overriding to ensure the fisheye works on top of their base styles */
    h1 .word:hover, h2 .word:hover, h3 .word:hover {
        color: var(--primary);
    }

    /* Ensure code blocks remain non-interactive */
    pre .word {
        display: inline;
        transition: none;
    }
    pre .word:hover,
    pre .word:hover + .word,
    pre .word:has(+ .word:hover) {
        color: inherit;
        text-shadow: none;
    }

    pre {
        max-width: 100%;
        overflow-x: hidden;
        white-space: pre-wrap;
        overflow-wrap: anywhere;
        word-break: normal;
    }

    pre code {
        background: transparent;
        padding: 0;
        color: var(--code-color);
        white-space: pre-wrap;
        overflow-wrap: anywhere;
        word-break: normal;
    }

    a,
    span:not(.sgt-math):not(.katex):not(.katex *),
    code,
    kbd,
    samp,
    var,
    mark,
    small,
    abbr,
    cite,
    strong,
    em,
    del,
    ins,
    sub,
    sup {
        max-width: 100%;
        overflow-wrap: anywhere;
        word-break: normal;
        white-space: normal;
    }

    a { color: var(--link-color); text-decoration: none; transition: color 0.2s, text-shadow 0.2s; cursor: pointer; }
    a .word { cursor: pointer; } /* Ensure link words show hand cursor */
    a:hover { color: var(--link-hover-color); text-shadow: 0 0 10px var(--link-shadow); text-decoration: none; }

    ul { padding-inline-start: 20px; margin: 0; }
    ol { padding-inline-start: max(22px, 1.3em); margin: 0; }
    li { margin: 2px 0; } /* Reduced from 4px */

    table {
        width: 100%;
        table-layout: fixed;
        border-collapse: separate;
        border-spacing: 0;
        margin: 12px 0; /* Reduced from 16px */
        border-radius: 8px;
        overflow: hidden;
        border: 1px solid var(--border-color);
        background: var(--table-bg);
    }
    th {
        background: var(--table-header-bg);
        padding: 8px 10px; /* Reduced from 10px */
        color: var(--primary);
        text-align: left;
        font-weight: 600;
        border-bottom: 1px solid var(--border-color);
    }
    td {
        padding: 6px 10px; /* Reduced from 8px */
        border-top: 1px solid var(--border-color);
    }
    tr:first-child td { border-top: none; }
    tr:hover td { background: var(--glass); }

    hr { border: none; height: 1px; background: var(--border-color); margin: 16px 0; } /* Reduced from 24px */
    img { max-width: 100%; border-radius: 8px; box-shadow: 0 4px 12px rgba(0,0,0,0.3); }

    /* Streaming chunk animation - blur-dissolve for ONLY new content */
    @keyframes stream-chunk-in {
        from {
            opacity: 0;
            filter: blur(4px);
            transform: translateX(-2px);
        }
        to {
            opacity: 1;
            filter: blur(0);
            transform: translateX(0);
        }
    }

    /* Legacy chunk-appear kept for compatibility */
    @keyframes chunk-appear {
        from {
            opacity: 0;
            filter: blur(4px);
        }
        to {
            opacity: 1;
            filter: blur(0);
        }
    }

    /* Class for newly streamed text */
    .streaming-new {
        display: inline;
        animation: stream-chunk-in 0.25s ease-out forwards;
    }

    /* Smooth transition for all direct body children during updates */
    body > * {
        transition: opacity 0.15s ease-out, filter 0.15s ease-out;
    }

    ::-webkit-scrollbar { display: none; }

    .sgt-math-inline {
        display: inline;
    }
    .sgt-math-display {
        display: block;
        text-align: center;
        overflow-x: auto;
        overflow-y: hidden;
        max-width: 100%;
        margin: 0.45em 0;
    }
    .katex {
        font-size: 1.12em;
        color: inherit;
        white-space: nowrap;
    }
    .katex, .katex * {
        overflow-wrap: normal;
        word-break: normal;
    }
    .katex span {
        max-width: none;
    }
    .katex .text, .katex .textrm {
        font-family: KaTeX_Main, 'Google Sans Flex', serif;
    }
    .katex-display {
        margin: 0;
    }
"#
    )
}

/// Get theme CSS variables based on mode
pub fn get_theme_css(is_dark: bool) -> String {
    if is_dark {
        r#"
        :root {
            --primary: #4fc3f7; /* Cyan 300 */
            --secondary: #81d4fa; /* Cyan 200 */
            --text-color: white;
            --h3-color: #b3e5fc; /* Cyan 100 */
            --h4-color: #e1f5fe; /* Cyan 50 */
            --code-color: #d4d4d4;
            --link-color: #82b1ff; /* Blue A100 */
            --link-hover-color: #448aff; /* Blue A200 */
            --link-shadow: rgba(68,138,255,0.4);
            --border-color: #333;
            --table-bg: rgba(0,0,0,0.2);
            --table-header-bg: #222;
            --glass: rgba(255, 255, 255, 0.03);
            --shadow-color: rgba(79, 195, 247, 0.6);
            --shadow-weak: rgba(79, 195, 247, 0.3);
            --result-outline: __SGT_SUBTLE_OUTLINE__;
            --sort-icon-filter: invert(1) brightness(200%) grayscale(100%);
            --bg: transparent;
        }
        "#
        .replace(
            "__SGT_SUBTLE_OUTLINE__",
            crate::overlay::result::subtle_outline_color(is_dark),
        )
    } else {
        r#"
        :root {
            --primary: #0288d1; /* Light Blue 700 */
            --secondary: #0277bd; /* Light Blue 800 */
            --text-color: #222;
            --h3-color: #01579b; /* Light Blue 900 */
            --h4-color: #0277bd;
            --code-color: #444;
            --link-color: #1976d2; /* Blue 700 */
            --link-hover-color: #0d47a1; /* Blue 900 */
            --link-shadow: rgba(13, 71, 161, 0.25);
            --border-color: #ddd;
            --table-bg: rgba(255,255,255,0.4);
            --table-header-bg: rgba(240,240,240,0.8);
            --glass: rgba(0, 0, 0, 0.03);
            --shadow-color: rgba(2, 136, 209, 0.4);
            --shadow-weak: rgba(2, 136, 209, 0.2);
            --result-outline: __SGT_SUBTLE_OUTLINE__;
            --sort-icon-filter: none;
            --bg: transparent;
        }
        "#
        .replace(
            "__SGT_SUBTLE_OUTLINE__",
            crate::overlay::result::subtle_outline_color(is_dark),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::get_markdown_css;

    #[test]
    fn ordered_list_gutter_is_compact_but_scales_with_fitted_text() {
        assert!(get_markdown_css().contains("ul { padding-inline-start: 20px"));
        assert!(get_markdown_css().contains("ol { padding-inline-start: max(22px, 1.3em)"));
        assert!(!get_markdown_css().contains("ul, ol { padding-left: 20px"));
    }

    #[test]
    fn hover_neighbors_inherit_each_cards_foreground_color() {
        assert!(get_markdown_css().contains(".word:hover + .word {\n        color: inherit;"));
        assert!(get_markdown_css().contains(".word:has(+ .word:hover) {\n        color: inherit;"));
        assert!(
            !get_markdown_css().contains(".word:hover + .word {\n        color: var(--h4-color)")
        );
    }
}
