//! Plain-text expansion of LaTeX math for Read Aloud, plus shared math fixture tests.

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
                "text" | "textrm" | "textbf" | "textit" | "textsf" | "texttt" | "textnormal"
                | "mathbf" | "mathrm" | "mathit" | "mathsf" | "mathtt" | "mathbb" | "mathcal"
                | "operatorname" | "boxed" => {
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
            let next_len = input[i + 1..].chars().next().map_or(0, char::len_utf8);
            i += 1 + next_len;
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
    use crate::overlay::result::markdown_view::conversion::render_for_compositor;
    use crate::overlay::result::markdown_view::math::{math_placeholder_html, protect_math};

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
            let expected: Vec<(bool, String)> = case["spans"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| {
                    (
                        item["display"].as_bool().unwrap(),
                        item["tex"].as_str().unwrap().to_string(),
                    )
                })
                .collect();
            let actual: Vec<(bool, String)> = protected
                .spans
                .iter()
                .map(|span| (span.display, span.tex.clone()))
                .collect();
            assert_eq!(actual, expected, "{name}");

            let body = render_for_compositor(markdown).body;
            assert!(!body.contains(&protected.prefix), "{name}: leaked token");
            for span in &protected.spans {
                assert!(!span.raw.is_empty(), "{name}: empty raw source");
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
            if let Some(required) = case.get("must_contain_html").and_then(|v| v.as_array()) {
                for needle in required {
                    let needle = needle.as_str().unwrap();
                    assert!(
                        body.contains(needle),
                        "{name}: missing expected html {needle} in {body}"
                    );
                }
            }
            if let Some(required) = case.get("must_contain_text").and_then(|v| v.as_array()) {
                let plain = strip_html_tags(&body);
                for needle in required {
                    let needle = needle.as_str().unwrap();
                    assert!(
                        plain.contains(needle),
                        "{name}: missing expected text {needle} in {plain}"
                    );
                }
            }
            if let Some(forbidden) = case.get("must_not_contain_html").and_then(|v| v.as_array()) {
                for bad in forbidden {
                    let bad = bad.as_str().unwrap();
                    assert!(!body.contains(bad), "{name}: unsafe html {bad} in {body}");
                }
            }
            if let Some(expected_rows) = case.get("expected_body_rows").and_then(|v| v.as_u64()) {
                let tbody = body
                    .split_once("<tbody>")
                    .and_then(|(_, rest)| rest.split_once("</tbody>"))
                    .map(|(inner, _)| inner)
                    .unwrap_or("");
                let actual_rows = tbody.matches("<tr>").count() as u64;
                assert_eq!(
                    actual_rows, expected_rows,
                    "{name}: expected {expected_rows} tbody rows, got {actual_rows} in {body}"
                );
            }
            if let Some(ordered) = case.get("expected_order").and_then(|v| v.as_array()) {
                let mut cursor = 0usize;
                for item in ordered {
                    let needle = item.as_str().unwrap();
                    let found = body[cursor..].find(needle).unwrap_or_else(|| {
                        panic!("{name}: missing ordered fragment {needle} after {cursor} in {body}")
                    });
                    cursor += found + needle.len();
                }
            }
        }
    }

    fn strip_html_tags(html: &str) -> String {
        let mut out = String::with_capacity(html.len());
        let mut in_tag = false;
        for ch in html.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => out.push(ch),
                _ => {}
            }
        }
        out.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&amp;", "&")
    }

    #[test]
    fn list_nested_indented_code_restores_raw_delimited_source() {
        let body = render_for_compositor("- Step:\n\n        echo $x$").body;
        assert!(body.contains("echo $x$"), "got {body}");
        assert!(!body.contains("sgt-math"), "got {body}");
        assert!(!body.contains("SGTMATH"), "got {body}");
    }
}
