pub(crate) fn runtime_fit_script() -> String {
    use crate::compressed_assets::{TextAsset, text};
    let mut script = String::with_capacity(
        text(TextAsset::FitFontScriptPart1).len() + text(TextAsset::FitFontScriptPart2).len(),
    );
    script.push_str(text(TextAsset::FitFontScriptPart1));
    script.push_str(text(TextAsset::FitFontScriptPart2));
    script
        .replace("__FIT_PHASE__", "fit_font_to_window_runtime")
        .replace("__STREAMING_MODE__", "Boolean(streaming)")
}

// Behaviour is covered by markdown_view/fit_runtime.test.cjs, which runs this
// composed script against a text layout model.
#[cfg(test)]
mod tests {
    use super::runtime_fit_script;

    #[test]
    fn runtime_composition_leaves_no_template_placeholder() {
        let script = runtime_fit_script();
        assert!(!script.contains("__FIT_PHASE__"));
        assert!(!script.contains("__STREAMING_MODE__"));
    }
}
