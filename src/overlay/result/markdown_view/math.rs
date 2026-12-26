//! LaTeX math detection for Markdown result rendering and spoken text.
//!
//! Protects inline (`$...$`, `\(...\)`) and display (`$$...$$`, `\[...\]`) math
//! spans before CommonMark parsing using the unified container stack shared with
//! `incremental.rs`, so nested lists, blockquotes, fenced/indented code, tables,
//! links, raw HTML attributes, prices, shell variables, and Markdown escapes
//! stay intact.

use super::html_utils::escape_html_text;
use super::math_container::{
    Container, find_multiline_display_close, is_fence_closer, is_table_separator_line,
    match_containers, next_line_is_table_separator, open_containers, parse_fence_opener,
};
use super::math_markdown::{
    find_closing_ticks, find_html_or_autolink_end, find_link_dest_close, find_same_line_seq,
    is_link_reference_definition,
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
    container_depth: usize,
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
    let mut line_body_start = 0usize;
    let mut at_line_start = true;
    let mut containers: Vec<Container> = Vec::new();
    let mut fence: Option<OpenFence> = None;
    let mut in_indented_code: Option<usize> = None;
    let mut can_start_indented_code = true;
    let mut in_table_block = false;
    let mut line_is_table = false;

    while i < len {
        if at_line_start {
            let line_start = i;
            let line_end = markdown[i..].find('\n').map_or(len, |off| i + off + 1);
            let line = markdown[i..line_end].trim_end_matches(['\r', '\n']);
            let (matched, after_matched) = match_containers(line, &containers);

            if let Some(open) = fence {
                if matched < open.container_depth {
                    fence = None;
                } else {
                    if matched == open.container_depth
                        && after_matched.leading_indent() <= 3
                        && is_fence_closer(after_matched.content(), open.marker, open.count)
                    {
                        fence = None;
                    }
                    out.push_str(&markdown[i..line_end]);
                    i = line_end;
                    continue;
                }
            }

            if let Some(code_depth) = in_indented_code {
                if matched >= code_depth
                    && (after_matched.content().is_empty() || after_matched.leading_indent() >= 4)
                {
                    out.push_str(&markdown[i..line_end]);
                    i = line_end;
                    continue;
                }
                in_indented_code = None;
            }

            if after_matched.content().is_empty() {
                containers.truncate(matched);
                can_start_indented_code = true;
                in_table_block = false;
                line_is_table = false;
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            containers.truncate(matched);
            if can_start_indented_code && after_matched.leading_indent() >= 4 {
                in_indented_code = Some(containers.len());
                can_start_indented_code = false;
                in_table_block = false;
                line_is_table = false;
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            let (opened, inner_cur) = open_containers(after_matched);
            let opened_any = !opened.is_empty();
            containers.extend(opened);
            can_start_indented_code = false;

            let inner_vis = inner_cur.leading_indent();
            let content = inner_cur.content();

            if opened_any && inner_vis >= 4 && !content.is_empty() {
                in_indented_code = Some(containers.len());
                in_table_block = false;
                line_is_table = false;
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            if inner_vis <= 3
                && let Some((marker, run)) = parse_fence_opener(content)
            {
                fence = Some(OpenFence {
                    marker,
                    count: run,
                    container_depth: containers.len(),
                });
                in_table_block = false;
                line_is_table = false;
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            if containers.is_empty() && inner_vis <= 3 && is_link_reference_definition(content) {
                in_table_block = false;
                line_is_table = false;
                out.push_str(&markdown[i..line_end]);
                i = line_end;
                continue;
            }

            let next_is_sep = line_end < len && {
                let next_end = markdown[line_end..]
                    .find('\n')
                    .map_or(len, |off| line_end + off + 1);
                let next_line = markdown[line_end..next_end].trim_end_matches(['\r', '\n']);
                next_line_is_table_separator(next_line, &containers)
            };
            if is_table_separator_line(inner_cur.slice) || next_is_sep {
                in_table_block = true;
            } else if !inner_cur.slice.contains('|') {
                in_table_block = false;
            }
            line_is_table = in_table_block || content.starts_with('|');
            line_body_start = line_start + inner_cur.offset;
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
                advance_line_tracking(markdown, i, close, &mut line_body_start, &mut at_line_start);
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
            advance_line_tracking(markdown, i, end, &mut line_body_start, &mut at_line_start);
            i = end;
            continue;
        }

        if bytes[i] == b'<'
            && let Some(end) = find_html_or_autolink_end(markdown, i)
        {
            out.push_str(&markdown[i..end]);
            advance_line_tracking(markdown, i, end, &mut line_body_start, &mut at_line_start);
            i = end;
            continue;
        }

        if bytes[i] == b'\\' && i + 1 < len {
            if bytes[i + 1] == b'[' {
                let block_open = !line_is_table && at_body_prefix(markdown, line_body_start, i);
                let matched = if let Some((end, next)) =
                    find_same_line_seq(bytes, i + 2, b"\\]", line_is_table)
                {
                    let tex = markdown[i + 2..end].trim();
                    is_valid_backslash_math_tex(tex).then(|| (next, tex.to_string()))
                } else if block_open {
                    find_multiline_display_close(markdown, i + 2, b"\\]", &containers)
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
                    advance_line_tracking(
                        markdown,
                        i,
                        next,
                        &mut line_body_start,
                        &mut at_line_start,
                    );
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
            advance_line_tracking(
                markdown,
                i,
                i + step,
                &mut line_body_start,
                &mut at_line_start,
            );
            i += step;
            continue;
        }

        if bytes[i] == b'$' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'$').count();
            if run == 2 {
                let block_open = !line_is_table && at_body_prefix(markdown, line_body_start, i);
                let matched = if block_open {
                    if let Some((end, next)) = find_same_line_seq(bytes, i + 2, b"$$", false) {
                        let tex = markdown[i + 2..end].trim();
                        is_valid_display_math_tex(tex).then(|| (next, tex.to_string()))
                    } else {
                        find_multiline_display_close(markdown, i + 2, b"$$", &containers)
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
                    advance_line_tracking(
                        markdown,
                        i,
                        next,
                        &mut line_body_start,
                        &mut at_line_start,
                    );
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

fn at_body_prefix(markdown: &str, line_body_start: usize, pos: usize) -> bool {
    pos >= line_body_start
        && markdown[line_body_start..pos]
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t'))
}

fn advance_line_tracking(
    markdown: &str,
    from: usize,
    to: usize,
    line_body_start: &mut usize,
    at_line_start: &mut bool,
) {
    let slice = &markdown[from..to];
    if let Some(last_nl) = slice.rfind('\n') {
        *line_body_start = from + last_nl + 1;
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
