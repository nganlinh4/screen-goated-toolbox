//! Parser-context prose math operator replacement and raw HTML literal tag tracking.
//!
//! Runs after Markdown parsing on coalesced prose text outside code blocks,
//! inline code, links, raw HTML literal elements (`<code>`, `<pre>`, `<kbd>`,
//! `<samp>`, `<script>`, `<style>`), and math spans, replacing stray operators
//! only when whitespace-separated between math-like operands.

use std::borrow::Cow;

use super::math::parse_placeholder_at;
use super::math_validate::is_unicode_math_letter;

/// Update `depth` for inline/block raw HTML literal elements (`<code>`,
/// `<pre>`, `<kbd>`, `<samp>`, `<script>`, `<style>`) so prose symbol
/// normalization and math expansion never mutate literal code elements.
pub(crate) fn update_html_literal_depth(html: &str, depth: &mut usize) {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if html[i..].starts_with("<!--") {
            if let Some(end) = html[i + 4..].find("-->") {
                i = i + 4 + end + 3;
                continue;
            }
            break;
        }
        let Some(gt_rel) = html[i + 1..].find('>') else {
            break;
        };
        let tag_end = i + 1 + gt_rel;
        let inner = html[i + 1..tag_end].trim();
        let (closing, rest) = match inner.strip_prefix('/') {
            Some(after) => (true, after.trim_start()),
            None => (false, inner),
        };
        let self_closing = !closing && rest.ends_with('/');
        let name_end = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
            .count();
        let name = &rest[..name_end];
        if !self_closing && is_html_literal_tag(name) {
            if closing {
                *depth = depth.saturating_sub(1);
            } else {
                *depth += 1;
            }
        }
        i = tag_end + 1;
    }
}

fn is_html_literal_tag(name: &str) -> bool {
    name.eq_ignore_ascii_case("code")
        || name.eq_ignore_ascii_case("pre")
        || name.eq_ignore_ascii_case("kbd")
        || name.eq_ignore_ascii_case("samp")
        || name.eq_ignore_ascii_case("script")
        || name.eq_ignore_ascii_case("style")
}

/// Replace stray standalone LaTeX math operators in parsed Markdown prose ONLY
/// when whitespace-separated between math-like operands.
pub(crate) fn replace_prose_math_symbols<'a>(text: &'a str, math_prefix: &str) -> Cow<'a, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out: Option<String> = None;
    let mut last = 0usize;
    let mut i = 0usize;

    while i < len {
        if bytes[i] == b'\\'
            && let Some((sym, end)) = prose_operator_between_operands(text, i, math_prefix)
        {
            let buf = out.get_or_insert_with(|| String::with_capacity(len));
            buf.push_str(&text[last..i]);
            buf.push_str(sym);
            last = end;
            i = end;
            continue;
        }
        i += 1;
    }

    match out {
        Some(mut buf) => {
            buf.push_str(&text[last..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(text),
    }
}

fn prose_operator_between_operands(
    text: &str,
    bs: usize,
    math_prefix: &str,
) -> Option<(&'static str, usize)> {
    let bytes = text.as_bytes();
    if bs == 0 || !matches!(bytes[bs - 1], b' ' | b'\t') {
        return None;
    }
    let name_start = bs + 1;
    let mut name_end = name_start;
    while name_end < bytes.len() && bytes[name_end].is_ascii_alphabetic() {
        name_end += 1;
    }
    if name_end == name_start {
        return None;
    }
    if !bytes
        .get(name_end)
        .is_some_and(|b| matches!(b, b' ' | b'\t'))
    {
        return None;
    }
    let sym = match &text[name_start..name_end] {
        "times" => "×",
        "div" => "÷",
        "cdot" => "·",
        "approx" => "≈",
        "le" | "leq" => "≤",
        "ge" | "geq" => "≥",
        "ne" | "neq" => "≠",
        "pm" => "±",
        "mp" => "∓",
        _ => return None,
    };
    let left = text[..bs].split_ascii_whitespace().next_back()?;
    let right = text[name_end..].split_ascii_whitespace().next()?;
    if is_prose_math_operand(left, math_prefix, true)
        && is_prose_math_operand(right, math_prefix, false)
    {
        Some((sym, name_end))
    } else {
        None
    }
}

fn is_prose_math_operand(raw: &str, math_prefix: &str, is_left: bool) -> bool {
    if raw.contains('\\') || raw.contains(':') {
        return false;
    }
    let token = if is_left {
        raw.trim_start_matches(['(', '[', '"', '\''])
    } else {
        raw.trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?', '"', '\''])
    };
    if token.is_empty() {
        return false;
    }
    if !math_prefix.is_empty()
        && let Some((_, consumed)) = parse_placeholder_at(token, math_prefix)
        && consumed == token.len()
    {
        return true;
    }
    if is_left && token.ends_with([')', ']']) {
        return true;
    }
    if !is_left && token.starts_with(['(', '[']) {
        return true;
    }
    let core = token
        .trim_start_matches(['+', '-', '−', '$', '€', '£', '¥', '₩', '₫'])
        .trim_end_matches(['%', '$', '€', '£', '¥', '₩', '₫']);
    if core.is_empty() {
        return false;
    }
    if core.bytes().any(|b| b.is_ascii_digit()) {
        return core.chars().all(|c| {
            c.is_ascii_digit()
                || matches!(c, '.' | ',' | '/' | '+' | '-' | '−')
                || c.is_ascii_alphabetic()
                || is_unicode_math_letter(c)
        });
    }
    let mut chars = core.chars();
    let Some(ch) = chars.next() else {
        return false;
    };
    chars.next().is_none() && (ch.is_ascii_alphabetic() || is_unicode_math_letter(ch))
}
