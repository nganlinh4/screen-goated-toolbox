use std::sync::{Arc, OnceLock};

static COMPOSITOR_DOCUMENT: OnceLock<Arc<str>> = OnceLock::new();

pub(super) fn compositor_document() -> Arc<str> {
    if let Some(document) = COMPOSITOR_DOCUMENT.get() {
        return document.clone();
    }
    let complete = crate::ui_assets::result_assets_ready() && super::font::bytes().is_some();
    if complete {
        return COMPOSITOR_DOCUMENT
            .get_or_init(|| build_compositor_document().into())
            .clone();
    }
    build_compositor_document().into()
}

fn build_compositor_document() -> String {
    let card_css = format!(
        r#"
:host{{display:block;width:100%;height:100%;overflow:hidden}}
.result-body,.result-body :not(.katex):not(.katex *){{font-family:'Google Sans Flex' !important}}
.result-body{{width:100%;height:100%;min-height:0;overflow:hidden;user-select:text}}
.result-body[data-sgt-mode="refining"]{{display:flex;align-items:center;justify-content:center;
text-align:center;padding:12px;font-style:italic;color:#aaa;font-size:16px}}
{}
{}
{}
{}
"#,
        crate::overlay::result::markdown_view::css::get_markdown_css()
            .replace(":root", ":host")
            .replace("body", ".result-body"),
        crate::overlay::html_components::grid_js::get_css(),
        crate::overlay::html_components::grid_js::get_lib_css(),
        crate::overlay::html_components::katex::get_layout_css(),
    );
    let card_css_json = serde_json::to_string(&card_css).expect("card CSS must serialize");
    super::html::render(&card_css_json)
}

#[cfg(test)]
mod tests {
    use super::compositor_document;
    use std::io::Write;
    use std::process::{Command, Stdio};

    /// `__SGT_NAME__` tokens left in the document. Runtime globals are always
    /// reached as `window.__SGT_NAME__`; the export font URL is substituted at
    /// export time.
    fn unsubstituted_placeholders(document: &str) -> Vec<&str> {
        let mut found = Vec::new();
        for (start, _) in document.match_indices("__SGT_") {
            if document[..start].ends_with('.') {
                continue;
            }
            let tail = &document[start + "__SGT_".len()..];
            let length = tail
                .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
                .unwrap_or(tail.len());
            let token = &document[start..start + "__SGT_".len() + length];
            if token.ends_with("__") && token != "__SGT_EXPORT_FONT_URL__" {
                found.push(token);
            }
        }
        found
    }

    #[test]
    #[ignore = "local timing of cold document composition"]
    fn measure_compositor_document() {
        use sha2::{Digest, Sha256};
        let expected = super::build_compositor_document();
        let start = std::time::Instant::now();
        const COUNT: u32 = 4;
        for _ in 0..COUNT {
            let document = std::hint::black_box(super::build_compositor_document());
            assert_eq!(document.len(), expected.len());
        }
        let nanos = (start.elapsed() / COUNT).as_nanos();
        let digest = Sha256::digest(expected.as_bytes());
        println!("compose_document {} {digest:x} {nanos}", expected.len());
    }

    #[test]
    fn every_document_placeholder_is_substituted() {
        assert_eq!(
            unsubstituted_placeholders(&compositor_document()),
            Vec::<&str>::new()
        );
        assert_eq!(
            unsubstituted_placeholders("a __SGT_LEFT__ window.__SGT_GLOBAL__ b"),
            vec!["__SGT_LEFT__"]
        );
    }

    /// Boots the composed document in a DOM and drives it through host
    /// commands and pointer input (`compositor_document_probe.cjs`).
    #[test]
    fn composed_document_boots_renders_cards_and_controls_and_handles_gestures() {
        let probe = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/overlay/result/scene_compositor/compositor_document_probe.cjs"
        );
        let mut child = Command::new("node")
            .arg(probe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("Node.js is required for the compositor document test");
        child
            .stdin
            .take()
            .expect("probe stdin")
            .write_all(compositor_document().as_bytes())
            .expect("document must reach the probe");
        let output = child.wait_with_output().expect("probe must finish");
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
