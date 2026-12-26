//! Text normalization, URL heuristics, tab-title cleanup, query excerpting, and UTF-8 truncation.

use super::matching::plain;

pub fn looks_like_url(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.contains(char::is_whitespace)
        && [
            "https://",
            "http://",
            "file://",
            "chrome://",
            "edge://",
            "about:",
            "view-source:",
        ]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
}

pub fn looks_like_browser_address(value: &str) -> bool {
    let trimmed = value.trim();
    if looks_like_url(trimmed) {
        return true;
    }
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return false;
    }
    let host = trimmed.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit_once('.').is_some_and(|(name, tld)| {
        !name.is_empty()
            && (2..=12).contains(&tld.len())
            && tld.bytes().all(|b| b.is_ascii_alphabetic())
    })
}

pub fn collapse_inline(raw: &str) -> String {
    let stripped: String = raw
        .chars()
        .filter(|&c| {
            !matches!(
                c,
                '\u{FFFC}' | '\u{FEFF}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            )
        })
        .collect();
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn clean_text(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for part in raw.replace("\r\n", "\n").split(['\n', '\r']) {
        let line = collapse_inline(part);
        if line.is_empty() {
            continue;
        }
        if lines.last().is_some_and(|prev| prev == &line) {
            continue;
        }
        lines.push(line);
    }
    lines.join("\n")
}

pub fn filter_by_query(text: &str, query: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return String::new();
    }
    let query_plain = plain(query);
    if query_plain.is_empty() {
        return text.to_string();
    }
    let mut matched: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| plain(line).contains(&query_plain))
        .map(|(idx, _)| idx)
        .collect();
    if matched.is_empty() {
        let tokens: Vec<&str> = query_plain.split_whitespace().collect();
        if tokens.len() > 1 {
            matched = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| {
                    let hay = plain(line);
                    tokens.iter().all(|tok| hay.contains(tok))
                })
                .map(|(idx, _)| idx)
                .collect();
        }
    }
    if matched.is_empty() {
        return String::new();
    }
    let mut keep = vec![false; lines.len()];
    for idx in matched {
        let from = idx.saturating_sub(1);
        let to = (idx + 1).min(lines.len() - 1);
        for slot in &mut keep[from..=to] {
            *slot = true;
        }
    }
    let mut out = Vec::new();
    let mut prev_kept = true;
    for (idx, line) in lines.iter().enumerate() {
        if keep[idx] {
            if !prev_kept && !out.is_empty() {
                out.push("...");
            }
            out.push(*line);
            prev_kept = true;
        } else {
            prev_kept = false;
        }
    }
    out.join("\n")
}

pub fn truncate_chars(text: &str, max_chars: usize) -> (String, bool) {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => (format!("{}…", text[..end].trim_end()), true),
        None => (text.to_string(), false),
    }
}

/// Strip a leading numeric unread count such as `(3) ` from a window or tab title.
pub fn strip_tab_status(name: &str) -> &str {
    let name = name.trim();
    match name
        .strip_prefix('(')
        .and_then(|rest| rest.split_once(") "))
    {
        Some((count, title))
            if !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            title.trim_start()
        }
        _ => name,
    }
}

/// Compare the leading title segment of two tabs ignoring unread counts and browser remarks.
pub fn may_be_same_tab(current: &str, recorded: &str) -> bool {
    let first_part = |name| strip_tab_status(name).split(" - ").next();
    first_part(current) == first_part(recorded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_strips_object_replacements_and_deduplicates_adjacent_lines() {
        let raw = "  Title\u{FFFC} One  \r\n\r\nTitle One\n\u{200b}  Second   line \rThird";
        assert_eq!(clean_text(raw), "Title One\nSecond line\nThird");
    }

    #[test]
    fn query_filter_keeps_neighboring_context_and_supports_multi_word_fallback() {
        let doc = "Header\nIntro\nPublished\nOct 14, 2026\nFooter\nPrice\n14,900\nEnd";
        assert_eq!(
            filter_by_query(doc, "Oct 14"),
            "Published\nOct 14, 2026\nFooter"
        );
        assert_eq!(
            filter_by_query(doc, "2026 oct"),
            "Published\nOct 14, 2026\nFooter"
        );
        assert_eq!(filter_by_query(doc, "missing term"), "");
    }

    #[test]
    fn url_detection_accepts_schemes_and_bare_domains_without_spaces() {
        assert!(looks_like_url("https://example.com/watch?v=1"));
        assert!(looks_like_url("chrome://settings"));
        assert!(!looks_like_url("example.com"));
        assert!(looks_like_browser_address("example.com/path"));
        assert!(!looks_like_browser_address("plain search query"));
        assert!(!looks_like_browser_address("hello.123"));
    }

    #[test]
    fn truncate_chars_preserves_utf8_boundaries() {
        let (out, cut) = truncate_chars("한글테스트", 3);
        assert_eq!(out, "한글테…");
        assert!(cut);
        let (same, cut) = truncate_chars("abc", 3);
        assert_eq!(same, "abc");
        assert!(!cut);
    }

    #[test]
    fn tab_status_stripping_and_comparison_ignore_unread_counts_and_remarks() {
        assert_eq!(strip_tab_status("(3) Example"), "Example");
        assert_eq!(strip_tab_status("(New) Example"), "(New) Example");
        assert_eq!(strip_tab_status("Example (3) "), "Example (3)");
        assert!(may_be_same_tab("Example - 비활성 탭", "(1) Example"));
        assert!(may_be_same_tab("Example", "Example - Thẻ không hoạt động"));
        assert!(!may_be_same_tab("Other Page", "Example"));
    }
}
