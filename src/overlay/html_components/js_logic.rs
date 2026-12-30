pub fn get(placeholder_text: &str, enable_inline_diff: bool) -> String {
    let placeholder_html = format!(
        r#"<span class="placeholder">{}</span>"#,
        crate::overlay::utils::escape_html(placeholder_text)
    );
    let placeholder_html_js = crate::overlay::utils::inline_script_json(
        &crate::overlay::utils::js_string_literal(&placeholder_html),
    );
    let card_logic =
        crate::compressed_assets::text(crate::compressed_assets::TextAsset::RealtimeCardLogic);
    sgt_templates::packed_format!(
        r###"        const inlineDiffEnabled = {enable_inline_diff};
        const placeholderHtml = {placeholder_html_js};

        window.getPlaceholderMarkup = () => placeholderHtml;
{card_logic}

        window.replaceText = function(text) {{
            if (!text) return clearText();
            rebuildStaticText(text, text.length);
            isFirstText = false;
            currentOldTextLength = text.length;
            previousFullText = text;
            minContentHeight = content.offsetHeight;
            content.style.minHeight = minContentHeight + 'px';
            const viewportHeight = viewport.offsetHeight;
            if (minContentHeight > viewportHeight) {{
                targetScrollTop = minContentHeight - viewportHeight;
            }} else {{
                targetScrollTop = 0;
            }}
            if (!animationFrame) {{
                animationFrame = requestAnimationFrame(animateScroll);
            }}
        }};

        // Host-driven model changes must not emit a user-selection event.
        function switchModel(modelName) {{
            const select = document.getElementById('translation-model-select');
            if (select) select.value = modelName;
        }}

        window.switchModel = switchModel;"###,
        placeholder_html_js = placeholder_html_js
    )
}
