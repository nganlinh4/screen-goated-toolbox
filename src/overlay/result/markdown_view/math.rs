//! LaTeX math detection for Markdown result rendering and spoken text.
//!
//! Protects inline (`$...$`, `\(...\)`) and display (`$$...$$`, `\[...\]`) math
//! spans before CommonMark parsing so underscores, backslashes, and asterisks
//! inside formulas are preserved verbatim, while prices (`$29/mo`, `29$/tháng`,
//! `Quán A ($$)`, `$4k (or 3k$)`, `Budget: $$ - $$$`), shell variables
//! (`$HOME/$USER`), table boundaries, code spans/blocks (including list and
//! quote-nested fences), links, raw HTML attributes, and Markdown escapes
//! (`Dear \[Name\]`, `\[order_id\]`, `Gọi \(ngày mai\) nhé`) stay untouched.

use super::html_utils::escape_html_text;
use super::math_markdown::{
    at_block_prefix, find_closing_ticks, find_html_or_autolink_end, find_link_dest_close,
    find_multiline_display_close, find_same_line_seq, is_fence_closer,
    is_link_reference_definition, is_table_separator_line, list_item_content_indent,
    parse_fence_opener, strip_quote_prefix, visual_indent,
};
use super::math_validate::{
    find_inline_dollar_close, is_valid_backslash_math_tex, is_valid_display_math_tex,
    is_valid_inline_dollar_tex,
};

pub(crate) use super::math_spoken::spoken_math;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MathSpan {
    pub(crate) display: bool,
    pub(crate) tex: String,
    pub(crate) raw: String,
}

pub(crate) enum MathPiece<'a> {
    Prose(&'a str),
    Span(&'a MathSpan),
}

pub(crate) struct ProtectedMath {
    pub(crate) text: String,
    pub(crate) spans: Vec<MathSpan>,
    pub(crate) prefix: String,
}

#[derive(Clone, Copy)]
struct OpenFence {
    marker: u8,
    count: usize,
    quote_depth: usize,
    container_indent: usize,
}

impl ProtectedMath {
    pub(crate) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Walk `text`, invoking `visit` for every prose slice and placeholder span.
    pub(crate) fn visit_pieces<'a>(&'a self, text: &'a str, mut visit: impl FnMut(MathPiece<'a>)) {
        if self.is_empty() || !text.contains(&self.prefix) {
            if !text.is_empty() {
                visit(MathPiece::Prose(text));
            }
            return;
        }
        let mut rest = text;
        while let Some(pos) = rest.find(&self.prefix) {
            if pos > 0 {
                visit(MathPiece::Prose(&rest[..pos]));
            }
            let after = &rest[pos..];
            if let Some((index, token_len)) = parse_placeholder_at(after, &self.prefix)
                && let Some(span) = self.spans.get(index)
            {
                visit(MathPiece::Span(span));
                rest = &after[token_len..];
                continue;
            }
            let step = self.prefix.len();
            visit(MathPiece::Prose(&after[..step]));
            rest = &after[step..];
        }
        if !rest.is_empty() {
            visit(MathPiece::Prose(rest));
        }
    }

    /// Replace any placeholder tokens with the original delimited Markdown source.
    pub(crate) fn restore_raw(&self, text: &str) -> String {
        if self.is_empty() || !text.contains(&self.prefix) {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        self.visit_pieces(text, |piece| match piece {
            MathPiece::Prose(prose) => out.push_str(prose),
            MathPiece::Span(span) => out.push_str(&span.raw),
        });
        out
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
    let mut line_start = 0usize;
    let mut at_line_start = true;
    let mut fence: Option<OpenFence> = None;
    let mut active_quote_depth = 0usize;
    let mut list_indents: Vec<usize> = Vec::new();
    let mut in_indented_code: Option<(usize, usize)> = None;
    let mut can_start_indented_code = true;
    let mut in_table_block = false;
    let mut line_is_table = false;
    let mut current_quote_depth = 0usize;
    let mut current_list_base = 0usize;

    while i < len {
        if at_line_start {
            line_start = i;
            let line_end = markdown[i..].find('\n').map_or(len, |off| i + off + 1);
            let line = markdown[i..line_end].trim_end_matches(['\r', '\n']);
            let (quote_depth, inner) = strip_quote_prefix(line);
            let vis = visual_indent(inner);
            let content = inner.trim_start_matches([' ', '\t']);

            if let Some(open) = fence {
                let container_ended = quote_depth < open.quote_depth
                    || (!content.is_empty()
                        && quote_depth == open.quote_depth
                        && vis < open.container_indent);
                if container_ended {
                    fence = None;
                } else {
                    if quote_depth == open.quote_depth
                        && vis >= open.container_indent
                        && vis <= open.container_indent + 3
                        && is_fence_closer(content, open.marker, open.count)
                    {
                        fence = None;
                    }
                    out.push_str(&markdown[i..line_end]);
                    i = line_end;
                    continue;
                }
            }

            if let Some((code_quote, code_indent)) = in_indented_code {
                if quote_depth == code_quote && (content.is_empty() || vis >= code_indent) {
                    out.push_str(&markdown[i..line_end]);
                    i = line_end;
                    continue;
                }
                in_indented_code = None;
            }

            if content.is_empty() {
                can_start_indented_code = true;
                in_table_block = false;
                line_is_table = false;
                if quote_depth < active_quote_depth {
                    list_indents.clear();
                    active_quote_depth = quote_depth;
                }
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            if quote_depth != active_quote_depth {
                list_indents.clear();
                if quote_depth > active_quote_depth {
                    can_start_indented_code = true;
                }
                active_quote_depth = quote_depth;
            }

            while list_indents.last().is_some_and(|&top| vis < top) {
                list_indents.pop();
            }
            let list_base = list_indents.last().copied().unwrap_or(0);

            if can_start_indented_code && vis >= list_base + 4 {
                in_indented_code = Some((quote_depth, list_base + 4));
                can_start_indented_code = false;
                in_table_block = false;
                line_is_table = false;
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            can_start_indented_code = false;

            if vis <= list_base + 3
                && let Some((content_indent, after_marker)) = list_item_content_indent(inner, vis)
            {
                list_indents.push(content_indent);
                if let Some((marker, run)) = parse_fence_opener(after_marker) {
                    fence = Some(OpenFence {
                        marker,
                        count: run,
                        quote_depth,
                        container_indent: content_indent,
                    });
                    in_table_block = false;
                    line_is_table = false;
                    out.push_str(&markdown[i..line_end]);
                    i = line_end;
                    continue;
                }
            }

            if vis <= list_base + 3
                && let Some((marker, run)) = parse_fence_opener(content)
            {
                fence = Some(OpenFence {
                    marker,
                    count: run,
                    quote_depth,
                    container_indent: list_base,
                });
                in_table_block = false;
                line_is_table = false;
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            if quote_depth == 0 && vis <= 3 && is_link_reference_definition(content) {
                in_table_block = false;
                line_is_table = false;
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            let next_line_is_sep = line_end < len && {
                let next_end = markdown[line_end..]
                    .find('\n')
                    .map_or(len, |off| line_end + off + 1);
                let next_line = markdown[line_end..next_end].trim_end_matches(['\r', '\n']);
                let (next_qd, next_inner) = strip_quote_prefix(next_line);
                next_qd == quote_depth && is_table_separator_line(next_inner)
            };
            if is_table_separator_line(inner) || next_line_is_sep {
                in_table_block = true;
            } else if !inner.contains('|') {
                in_table_block = false;
            }
            let trimmed = content.trim_end();
            line_is_table = in_table_block || trimmed.starts_with('|') || trimmed.ends_with('|');
            current_quote_depth = quote_depth;
            current_list_base = list_indents.last().copied().unwrap_or(0);

            at_line_start = false;
        }

        if bytes[i] == b'\n' {
            out.push('\n');
            i += 1;
            at_line_start = true;
            continue;
        }

        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if let Some(close) = find_closing_ticks(bytes, i + run, run) {
                out.push_str(&markdown[i..close]);
                advance_line_tracking(markdown, i, close, &mut line_start, &mut at_line_start);
                i = close;
            } else {
                out.push_str(&markdown[i..i + run]);
                i += run;
            }
            continue;
        }

        if bytes[i] == b']'
            && bytes.get(i + 1) == Some(&b'(')
            && let Some(end) = find_link_dest_close(bytes, i + 2)
        {
            out.push_str(&markdown[i..end]);
            advance_line_tracking(markdown, i, end, &mut line_start, &mut at_line_start);
            i = end;
            continue;
        }

        if bytes[i] == b'<'
            && let Some(end) = find_html_or_autolink_end(markdown, i)
        {
            out.push_str(&markdown[i..end]);
            advance_line_tracking(markdown, i, end, &mut line_start, &mut at_line_start);
            i = end;
            continue;
        }

        if bytes[i] == b'\\' && i + 1 < len {
            if bytes[i + 1] == b'[' {
                let block_open = !line_is_table && at_block_prefix(&markdown[line_start..i]);
                let matched = if let Some((end, next)) =
                    find_same_line_seq(bytes, i + 2, b"\\]", line_is_table)
                {
                    let tex = markdown[i + 2..end].trim();
                    is_valid_backslash_math_tex(tex).then(|| (next, tex.to_string()))
                } else if block_open {
                    find_multiline_display_close(
                        markdown,
                        i + 2,
                        b"\\]",
                        current_quote_depth,
                        current_list_base,
                    )
                    .filter(|(_, tex)| is_valid_backslash_math_tex(tex))
                } else {
                    None
                };
                if let Some((next, tex)) = matched {
                    push_span(
                        &mut out,
                        &mut spans,
                        &prefix,
                        true,
                        &tex,
                        &markdown[i..next],
                    );
                    advance_line_tracking(markdown, i, next, &mut line_start, &mut at_line_start);
                    i = next;
                    continue;
                }
            }
            if bytes[i + 1] == b'('
                && let Some((end, next)) = find_same_line_seq(bytes, i + 2, b"\\)", line_is_table)
            {
                let tex = markdown[i + 2..end].trim();
                if is_valid_backslash_math_tex(tex) {
                    push_span(
                        &mut out,
                        &mut spans,
                        &prefix,
                        false,
                        tex,
                        &markdown[i..next],
                    );
                    i = next;
                    continue;
                }
            }
            let next_char_len = markdown[i + 1..].chars().next().map_or(0, char::len_utf8);
            let step = 1 + next_char_len;
            out.push_str(&markdown[i..i + step]);
            advance_line_tracking(markdown, i, i + step, &mut line_start, &mut at_line_start);
            i += step;
            continue;
        }

        if bytes[i] == b'$' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'$').count();
            if run == 2 {
                let block_open = !line_is_table && at_block_prefix(&markdown[line_start..i]);
                let matched = if block_open {
                    if let Some((end, next)) = find_same_line_seq(bytes, i + 2, b"$$", false) {
                        let tex = markdown[i + 2..end].trim();
                        is_valid_display_math_tex(tex).then(|| (next, tex.to_string()))
                    } else {
                        find_multiline_display_close(
                            markdown,
                            i + 2,
                            b"$$",
                            current_quote_depth,
                            current_list_base,
                        )
                        .filter(|(_, tex)| is_valid_display_math_tex(tex))
                    }
                } else if let Some((end, next)) =
                    find_same_line_seq(bytes, i + 2, b"$$", line_is_table)
                {
                    let tex = markdown[i + 2..end].trim();
                    (!tex.is_empty() && is_valid_inline_dollar_tex(tex))
                        .then(|| (next, tex.to_string()))
                } else {
                    None
                };
                if let Some((next, tex)) = matched {
                    push_span(
                        &mut out,
                        &mut spans,
                        &prefix,
                        true,
                        &tex,
                        &markdown[i..next],
                    );
                    advance_line_tracking(markdown, i, next, &mut line_start, &mut at_line_start);
                    i = next;
                    continue;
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
            if let Some((end, next)) = find_inline_dollar_close(markdown, i, line_is_table) {
                let tex = &markdown[i + 1..end];
                if !tex.is_empty() {
                    push_span(
                        &mut out,
                        &mut spans,
                        &prefix,
                        false,
                        tex,
                        &markdown[i..next],
                    );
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

fn advance_line_tracking(
    markdown: &str,
    from: usize,
    to: usize,
    line_start: &mut usize,
    at_line_start: &mut bool,
) {
    let slice = &markdown[from..to];
    if let Some(last_nl) = slice.rfind('\n') {
        *line_start = from + last_nl + 1;
        *at_line_start = last_nl + 1 == slice.len();
    }
}

fn push_span(
    out: &mut String,
    spans: &mut Vec<MathSpan>,
    prefix: &str,
    display: bool,
    tex: &str,
    raw: &str,
) {
    let idx = spans.len();
    spans.push(MathSpan {
        display,
        tex: tex.to_string(),
        raw: raw.to_string(),
    });
    out.push_str(&format!("{prefix}{idx}E"));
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
