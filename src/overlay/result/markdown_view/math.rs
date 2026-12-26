//! LaTeX math detection for Markdown result rendering and spoken text.
//!
//! Protects inline (`$...$`, `\(...\)`) and display (`$$...$$`, `\[...\]`) math
//! spans before CommonMark parsing so underscores, backslashes, and asterisks
//! inside formulas are preserved verbatim, while currency amounts (`$29/mo`,
//! `$79 to $84/mo`, `\$5`), code spans, and fenced code blocks stay untouched.

use super::html_utils::escape_html_text;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MathSpan {
    pub(crate) display: bool,
    pub(crate) tex: String,
}

pub(crate) struct ProtectedMath {
    pub(crate) text: String,
    pub(crate) spans: Vec<MathSpan>,
    pub(crate) prefix: String,
}

impl ProtectedMath {
    pub(crate) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }
}

pub(crate) fn math_placeholder_html(span: &MathSpan) -> String {
    let class = if span.display {
        "sgt-math sgt-math-display"
    } else {
        "sgt-math sgt-math-inline"
    };
    format!(
        "<span class=\"{class}\">{}</span>",
        escape_html_text(&span.tex)
    )
}

/// Extract math spans and replace each with an ASCII-alphanumeric placeholder
/// token that CommonMark will neither format nor split.
pub(crate) fn protect_math(markdown: &str) -> ProtectedMath {
    let mut prefix = String::from("SGTMATH");
    while markdown.contains(&prefix) {
        prefix.push('X');
    }

    let bytes = markdown.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut spans = Vec::new();
    let mut i = 0usize;
    let mut at_line_start = true;
    let mut fence: Option<(u8, usize)> = None;

    while i < len {
        if at_line_start {
            let line_end = markdown[i..].find('\n').map_or(len, |off| i + off + 1);
            let line = markdown[i..line_end].trim_end_matches(['\r', '\n']);
            let indent = line.bytes().take_while(|&b| b == b' ').count();
            let content = &line[indent..];

            if let Some((marker, count)) = fence {
                let run = content.bytes().take_while(|&b| b == marker).count();
                if indent <= 3 && run >= count && content[run..].trim().is_empty() {
                    fence = None;
                }
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }
            if indent <= 3
                && let Some(&marker) = content
                    .as_bytes()
                    .first()
                    .filter(|b| matches!(b, b'`' | b'~'))
            {
                let run = content.bytes().take_while(|&b| b == marker).count();
                if run >= 3 && (marker == b'~' || !content[run..].contains('`')) {
                    fence = Some((marker, run));
                    out.push_str(&markdown[i..line_end]);
                    i = line_end;
                    continue;
                }
            }
            at_line_start = false;
        }

        if bytes[i] == b'\n' {
            out.push('\n');
            i += 1;
            at_line_start = true;
            continue;
        }

        // Inline code spans keep all `$` and `\(` untouched.
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if let Some(close) = find_closing_ticks(bytes, i + run, run) {
                out.push_str(&markdown[i..close]);
                at_line_start = markdown[i..close].ends_with('\n');
                i = close;
            } else {
                out.push_str(&markdown[i..i + run]);
                i += run;
            }
            continue;
        }

        // Backslash-prefixed math delimiters (`\[...\]`, `\(...\)`) or escapes (`\$`).
        if bytes[i] == b'\\' && i + 1 < len {
            if bytes[i + 1] == b'['
                && let Some((end, next)) = find_unescaped_seq(bytes, i + 2, b"\\]", true)
            {
                let tex = markdown[i + 2..end].trim();
                if !tex.is_empty() {
                    push_span(&mut out, &mut spans, &prefix, true, tex);
                    i = next;
                    continue;
                }
            }
            if bytes[i + 1] == b'('
                && let Some((end, next)) = find_unescaped_seq(bytes, i + 2, b"\\)", false)
            {
                let tex = markdown[i + 2..end].trim();
                if !tex.is_empty() {
                    push_span(&mut out, &mut spans, &prefix, false, tex);
                    i = next;
                    continue;
                }
            }
            let next_char_len = markdown[i + 1..].chars().next().map_or(0, char::len_utf8);
            let step = 1 + next_char_len;
            out.push_str(&markdown[i..i + step]);
            at_line_start = markdown[i..i + step].ends_with('\n');
            i += step;
            continue;
        }

        // Dollar delimiters (`$$...$$` display, `$...$` Pandoc-rule inline).
        if bytes[i] == b'$' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'$').count();
            if run == 2 {
                if let Some((end, next)) = find_unescaped_seq(bytes, i + 2, b"$$", true) {
                    let tex = markdown[i + 2..end].trim();
                    if !tex.is_empty() {
                        push_span(&mut out, &mut spans, &prefix, true, tex);
                        i = next;
                        continue;
                    }
                }
                out.push_str("$$");
                i += 2;
                continue;
            }
            if run > 2 {
                out.push_str(&markdown[i..i + run]);
                i += run;
                continue;
            }
            if let Some((end, next)) = find_inline_dollar_close(bytes, i + 1) {
                let tex = &markdown[i + 1..end];
                if !tex.is_empty() {
                    push_span(&mut out, &mut spans, &prefix, false, tex);
                    i = next;
                    continue;
                }
            }
            out.push('$');
            i += 1;
            continue;
        }

        let ch_len = markdown[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&markdown[i..i + ch_len]);
        i += ch_len;
    }

    ProtectedMath {
        text: out,
        spans,
        prefix,
    }
}

fn push_span(out: &mut String, spans: &mut Vec<MathSpan>, prefix: &str, display: bool, tex: &str) {
    let idx = spans.len();
    spans.push(MathSpan {
        display,
        tex: tex.to_string(),
    });
    out.push_str(&format!("{prefix}{idx}E"));
}

fn find_closing_ticks(bytes: &[u8], mut pos: usize, ticks: usize) -> Option<usize> {
    let len = bytes.len();
    while pos < len {
        if bytes[pos] == b'`' {
            let run = bytes[pos..].iter().take_while(|&&b| b == b'`').count();
            if run == ticks {
                return Some(pos + run);
            }
            pos += run;
        } else {
            pos += 1;
        }
    }
    None
}

fn is_escaped(bytes: &[u8], pos: usize) -> bool {
    let mut backslashes = 0usize;
    let mut cursor = pos;
    while cursor > 0 && bytes[cursor - 1] == b'\\' {
        backslashes += 1;
        cursor -= 1;
    }
    backslashes % 2 == 1
}

fn has_blank_line(bytes: &[u8], pos: usize) -> bool {
    if bytes.get(pos) != Some(&b'\n') {
        return false;
    }
    let mut next = pos + 1;
    while next < bytes.len() && bytes[next] == b'\r' {
        next += 1;
    }
    bytes.get(next) == Some(&b'\n')
}

fn find_unescaped_seq(
    bytes: &[u8],
    start: usize,
    delim: &[u8],
    allow_blank_lines: bool,
) -> Option<(usize, usize)> {
    let len = bytes.len();
    let dlen = delim.len();
    let mut pos = start;
    while pos + dlen <= len {
        if !allow_blank_lines && has_blank_line(bytes, pos) {
            return None;
        }
        if &bytes[pos..pos + dlen] == delim && !is_escaped(bytes, pos) {
            return Some((pos, pos + dlen));
        }
        pos += 1;
    }
    None
}

/// Pandoc/GitHub inline `$...$` rules:
/// - opening `$` is not followed by ASCII whitespace,
/// - no blank line inside,
/// - the first unescaped `$` must close cleanly: not preceded by whitespace,
///   not `$$`, and not immediately followed by an ASCII digit (`$29...$79`).
fn find_inline_dollar_close(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let len = bytes.len();
    if start >= len || bytes[start].is_ascii_whitespace() {
        return None;
    }
    let mut pos = start;
    while pos < len {
        if has_blank_line(bytes, pos) {
            return None;
        }
        if bytes[pos] == b'\\' {
            pos += 2;
            continue;
        }
        if bytes[pos] == b'$' {
            if pos == start
                || bytes[pos - 1].is_ascii_whitespace()
                || bytes.get(pos + 1) == Some(&b'$')
                || bytes.get(pos + 1).is_some_and(u8::is_ascii_digit)
            {
                return None;
            }
            return Some((pos, pos + 1));
        }
        pos += 1;
    }
    None
}

/// Convert a placeholder token index from `text` starting at `prefix`.
pub(crate) fn parse_placeholder_at(text: &str, prefix: &str) -> Option<(usize, usize)> {
    let rest = text.strip_prefix(prefix)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || rest.as_bytes().get(digits) != Some(&b'E') {
        return None;
    }
    let index = rest[..digits].parse::<usize>().ok()?;
    Some((index, prefix.len() + digits + 1))
}

/// Convert a LaTeX expression into readable plain text for Read Aloud.
pub(crate) fn spoken_math(tex: &str) -> String {
    let mut out = String::with_capacity(tex.len());
    render_spoken_slice(tex, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn render_spoken_slice(input: &str, out: &mut String) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let ch = input[i..].chars().next().unwrap();
        if ch == '\\' {
            if i + 1 >= len {
                break;
            }
            let next = input[i + 1..].chars().next().unwrap();
            if next == '\\' {
                out.push_str(", ");
                i += 2;
                continue;
            }
            if !next.is_ascii_alphabetic() {
                match next {
                    ',' | ';' | ':' | ' ' => out.push(' '),
                    '!' => {}
                    '%' | '$' | '#' | '&' | '_' | '{' | '}' => out.push(next),
                    _ => {}
                }
                i += 1 + next.len_utf8();
                continue;
            }
            let name_start = i + 1;
            let mut name_end = name_start;
            while name_end < len && bytes[name_end].is_ascii_alphabetic() {
                name_end += 1;
            }
            let cmd = &input[name_start..name_end];
            i = name_end;

            match cmd {
                "frac" | "dfrac" | "tfrac" => {
                    if let Some((num, after_num)) = take_group(input, i)
                        && let Some((den, after_den)) = take_group(input, after_num)
                    {
                        render_spoken_slice(num, out);
                        out.push_str(" / ");
                        render_spoken_slice(den, out);
                        i = after_den;
                        continue;
                    }
                }
                "sqrt" => {
                    let after_opt = skip_optional_bracket(input, i);
                    if let Some((radicand, after_rad)) = take_group(input, after_opt) {
                        out.push_str("√(");
                        render_spoken_slice(radicand, out);
                        out.push(')');
                        i = after_rad;
                        continue;
                    }
                }
                "begin" | "end" => {
                    if let Some((_, after)) = take_group(input, i) {
                        out.push(' ');
                        i = after;
                        continue;
                    }
                }
                "text" | "textrm" | "textbf" | "textit" | "mathbf" | "mathrm" | "mathit"
                | "mathsf" | "mathtt" | "mathbb" | "mathcal" | "operatorname" | "boxed" => {
                    if let Some((inner, after)) = take_group(input, i) {
                        render_spoken_slice(inner, out);
                        i = after;
                        continue;
                    }
                }
                "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "displaystyle"
                | "textstyle" | "scriptstyle" | "limits" | "nolimits" => {}
                "quad" | "qquad" => out.push(' '),
                _ => {
                    if let Some(sym) = math_symbol(cmd) {
                        out.push_str(sym);
                    } else {
                        out.push(' ');
                        out.push_str(cmd);
                        out.push(' ');
                    }
                }
            }
            continue;
        }
        match ch {
            '{' | '}' => {}
            '&' => out.push(' '),
            _ => out.push(ch),
        }
        i += ch.len_utf8();
    }
}

fn skip_spaces(input: &str, mut pos: usize) -> usize {
    let bytes = input.as_bytes();
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    pos
}

fn skip_optional_bracket(input: &str, pos: usize) -> usize {
    let pos = skip_spaces(input, pos);
    if input.as_bytes().get(pos) != Some(&b'[') {
        return pos;
    }
    let Some(close) = input[pos + 1..].find(']') else {
        return pos;
    };
    pos + 1 + close + 1
}

fn take_group(input: &str, pos: usize) -> Option<(&str, usize)> {
    let start = skip_spaces(input, pos);
    let bytes = input.as_bytes();
    if bytes.get(start) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some((&input[start + 1..i], i + 1));
            }
        }
        i += 1;
    }
    None
}

fn math_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "times" => " × ",
        "cdot" => " · ",
        "div" => " ÷ ",
        "pm" => " ± ",
        "mp" => " ∓ ",
        "approx" => " ≈ ",
        "neq" | "ne" => " ≠ ",
        "leq" | "le" => " ≤ ",
        "geq" | "ge" => " ≥ ",
        "infty" => "∞",
        "to" | "rightarrow" => " → ",
        "leftarrow" => " ← ",
        "Rightarrow" => " ⇒ ",
        "pi" => "π",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "Delta" => "Δ",
        "theta" => "θ",
        "lambda" => "λ",
        "mu" => "μ",
        "sigma" => "σ",
        "Sigma" => "Σ",
        "omega" => "ω",
        "Omega" => "Ω",
        "sum" => "∑",
        "int" => "∫",
        "partial" => "∂",
        "circ" | "degree" => "°",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::result::markdown_view::conversion::render_for_compositor;

    #[test]
    fn shared_markdown_math_fixture_matches_detection_and_rendering() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../parity-fixtures/preset-system/markdown-math.json"
        ))
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let markdown = case["markdown"].as_str().unwrap();
            let protected = protect_math(markdown);
            let expected: Vec<MathSpan> = case["spans"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| MathSpan {
                    display: item["display"].as_bool().unwrap(),
                    tex: item["tex"].as_str().unwrap().to_string(),
                })
                .collect();
            assert_eq!(protected.spans, expected, "{name}");

            let body = render_for_compositor(markdown).body;
            assert!(!body.contains(&protected.prefix), "{name}: leaked token");
            for span in &expected {
                let expected_html = math_placeholder_html(span);
                assert!(
                    body.contains(&expected_html),
                    "{name}: missing {expected_html} in {body}"
                );
            }
            if expected.is_empty() {
                assert!(
                    !body.contains("sgt-math"),
                    "{name}: unexpected math in {body}"
                );
            }
            if let Some(forbidden) = case.get("must_not_contain_html").and_then(|v| v.as_array()) {
                for bad in forbidden {
                    let bad = bad.as_str().unwrap();
                    assert!(!body.contains(bad), "{name}: unsafe html {bad} in {body}");
                }
            }
        }
    }
}
