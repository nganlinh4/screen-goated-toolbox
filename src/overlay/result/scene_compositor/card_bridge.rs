pub(super) fn with_card_bridge(mut html: String) -> String {
    use crate::compressed_assets::{TextAsset, text};
    // Preserve recognized valid doctypes. For malformed doctypes, insert at
    // byte zero: an HTML parser can terminate a bogus doctype inside quotes.
    let start = html.trim_start_matches('\u{feff}').trim_start();
    let position = leading_html_doctype_end(start)
        .map(|end| html.len() - start.len() + end)
        .unwrap_or(0);
    html.insert_str(position, text(TextAsset::CardBridge).trim_end());
    html
}

fn leading_html_doctype_end(input: &str) -> Option<usize> {
    fn space(byte: u8) -> bool {
        matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
    }
    fn skip_space(bytes: &[u8], index: &mut usize) {
        while bytes.get(*index).is_some_and(|byte| space(*byte)) {
            *index += 1;
        }
    }
    fn quoted(bytes: &[u8], index: &mut usize) -> Option<()> {
        let quote = *bytes.get(*index)?;
        if quote != b'\'' && quote != b'"' {
            return None;
        }
        *index += 1;
        while *bytes.get(*index)? != quote {
            *index += 1;
        }
        *index += 1;
        Some(())
    }

    let bytes = input.as_bytes();
    if !bytes.get(..9)?.eq_ignore_ascii_case(b"<!doctype") || !space(*bytes.get(9)?) {
        return None;
    }
    let mut index = 9;
    skip_space(bytes, &mut index);
    if !bytes.get(index..index + 4)?.eq_ignore_ascii_case(b"html") {
        return None;
    }
    index += 4;
    if *bytes.get(index)? == b'>' {
        return Some(index + 1);
    }
    if !space(*bytes.get(index)?) {
        return None;
    }
    skip_space(bytes, &mut index);
    if *bytes.get(index)? == b'>' {
        return Some(index + 1);
    }
    let public = if bytes.get(index..index + 6)?.eq_ignore_ascii_case(b"public") {
        true
    } else if bytes.get(index..index + 6)?.eq_ignore_ascii_case(b"system") {
        false
    } else {
        return None;
    };
    index += 6;
    if !space(*bytes.get(index)?) {
        return None;
    }
    skip_space(bytes, &mut index);
    quoted(bytes, &mut index)?;
    let previous = index;
    skip_space(bytes, &mut index);
    if public && index > previous && matches!(bytes.get(index), Some(b'\'' | b'"')) {
        quoted(bytes, &mut index)?;
        skip_space(bytes, &mut index);
    }
    (*bytes.get(index)? == b'>').then_some(index + 1)
}

#[cfg(test)]
mod tests {
    use super::{leading_html_doctype_end, with_card_bridge};

    #[test]
    fn isolated_document_bridge_preserves_authored_body_and_scripts() {
        let html = with_card_bridge("<html><body></body></html>".to_string());

        assert!(html.contains("style.setProperty('user-select', 'text', 'important')"));
        assert!(html.contains("postToParent({ type: 'copy_selection', text: text })"));
        assert!(html.contains("postToParent({ type: 'card_navigation', url: url })"));
        assert!(!html.contains("anchor.target === '_blank'"));
        assert!(html.contains("postToParent({ type: 'fit_complete' })"));
        assert!(html.contains("window.__SGT_CANCEL_FIT_FRAME__ = cancelBridgeFrame"));
        assert!(!html.contains("document.body.innerHTML"));
        assert!(!html.contains("window.__SGT_APPLY_STREAM_UPDATE__"));
        assert!(!html.contains("commandType === 'finalize'"));
    }

    #[test]
    fn bootstrap_precedes_authored_script_and_preserves_doctype() {
        for source in [
            "<!DOCTYPE html><html><head><script>authored()</script></head></html>",
            "<!DOCTYPE html SYSTEM \"x>y\"><html><script>authored()</script></html>",
            "<!DOCTYPE html WUT \"x><script>authored()</script>\" >",
            "<html><head><script>authored()</script></head></html>",
        ] {
            let html = with_card_bridge(source.to_string());
            assert!(
                html.find("var bootstrap = document.currentScript").unwrap()
                    < html.find("authored()").unwrap()
            );
            if source.starts_with("<!DOCTYPE html>") || source.contains("SYSTEM") {
                assert!(html.starts_with(source.split_once('>').unwrap().0));
            }
        }
        let valid = "<!doctype html SYSTEM \"x>y\"><html>";
        assert_eq!(
            leading_html_doctype_end(valid),
            Some(valid.find("\">").unwrap() + 2)
        );
        assert_eq!(
            leading_html_doctype_end("<!doctype html WUT \"x><script>authored()</script>\" >"),
            None
        );
    }
}
