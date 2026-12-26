//! Unified CommonMark container stack (`Quote` / `ListItem`), fence/table block
//! classifiers, and container-bounded multiline display math closing shared by
//! `math.rs` and `incremental.rs`.

use super::math_markdown::is_escaped;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Container {
    Quote,
    /// List item whose continuation lines begin at `content_indent` visual
    /// columns relative to its enclosing container.
    ListItem(usize),
}

#[derive(Clone, Copy)]
pub(crate) struct LineCursor<'a> {
    pub(crate) slice: &'a str,
    /// Byte offset of `slice` from the start of the line.
    pub(crate) offset: usize,
    /// Virtual spaces remaining from a partially consumed tab stop.
    pub(crate) pad_spaces: usize,
    /// Visual column of the start of `slice` on the original line.
    pub(crate) col: usize,
}

impl<'a> LineCursor<'a> {
    pub(crate) fn new(line: &'a str) -> Self {
        Self {
            slice: line,
            offset: 0,
            pad_spaces: 0,
            col: 0,
        }
    }

    pub(crate) fn leading_indent(&self) -> usize {
        let mut extra = self.pad_spaces;
        let mut c = self.col;
        for b in self.slice.bytes() {
            match b {
                b' ' => {
                    extra += 1;
                    c += 1;
                }
                b'\t' => {
                    let step = 4 - (c % 4);
                    extra += step;
                    c += step;
                }
                _ => break,
            }
        }
        extra
    }

    pub(crate) fn content(&self) -> &'a str {
        self.slice.trim_start_matches([' ', '\t'])
    }

    fn consume_columns(self, required: usize) -> Option<Self> {
        if self.pad_spaces >= required {
            return Some(Self {
                pad_spaces: self.pad_spaces - required,
                ..self
            });
        }
        let mut need = required - self.pad_spaces;
        let mut c = self.col;
        let mut idx = 0usize;
        for b in self.slice.bytes() {
            if need == 0 {
                break;
            }
            match b {
                b' ' => {
                    need -= 1;
                    c += 1;
                    idx += 1;
                }
                b'\t' => {
                    let step = 4 - (c % 4);
                    c += step;
                    idx += 1;
                    if step >= need {
                        return Some(Self {
                            slice: &self.slice[idx..],
                            offset: self.offset + idx,
                            pad_spaces: step - need,
                            col: c,
                        });
                    }
                    need -= step;
                }
                _ => return None,
            }
        }
        (need == 0).then_some(Self {
            slice: &self.slice[idx..],
            offset: self.offset + idx,
            pad_spaces: 0,
            col: c,
        })
    }

    fn consume_quote(self) -> Option<Self> {
        if self.leading_indent() > 3 {
            return None;
        }
        let mut c = self.col;
        let mut idx = 0usize;
        let bytes = self.slice.as_bytes();
        while idx < bytes.len() {
            match bytes[idx] {
                b' ' => {
                    c += 1;
                    idx += 1;
                }
                b'\t' => {
                    c += 4 - (c % 4);
                    idx += 1;
                }
                _ => break,
            }
        }
        if bytes.get(idx) != Some(&b'>') {
            return None;
        }
        idx += 1;
        c += 1;
        let pad = match bytes.get(idx) {
            Some(&b' ') => {
                idx += 1;
                c += 1;
                0
            }
            Some(&b'\t') => {
                let step = 4 - (c % 4);
                idx += 1;
                c += step;
                step - 1
            }
            _ => 0,
        };
        Some(Self {
            slice: &self.slice[idx..],
            offset: self.offset + idx,
            pad_spaces: pad,
            col: c,
        })
    }

    fn consume_list_item(self) -> Option<(usize, Self)> {
        let indent = self.leading_indent();
        if indent > 3 {
            return None;
        }
        let mut c = self.col;
        let mut idx = 0usize;
        let bytes = self.slice.as_bytes();
        while idx < bytes.len() {
            match bytes[idx] {
                b' ' => {
                    c += 1;
                    idx += 1;
                }
                b'\t' => {
                    c += 4 - (c % 4);
                    idx += 1;
                }
                _ => break,
            }
        }
        let content = &self.slice[idx..];
        let cbytes = content.as_bytes();
        let marker_len = if cbytes
            .first()
            .is_some_and(|b| matches!(b, b'-' | b'*' | b'+'))
        {
            1
        } else {
            let digits = cbytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 0
                && digits <= 9
                && cbytes.get(digits).is_some_and(|b| matches!(b, b'.' | b')'))
            {
                digits + 1
            } else {
                return None;
            }
        };
        idx += marker_len;
        c += marker_len;
        let rest = &self.slice[idx..];
        if rest.is_empty() {
            return Some((
                indent + marker_len + 1,
                Self {
                    slice: "",
                    offset: self.offset + idx,
                    pad_spaces: 0,
                    col: c,
                },
            ));
        }
        if !rest
            .as_bytes()
            .first()
            .is_some_and(|b| matches!(b, b' ' | b'\t'))
        {
            return None;
        }

        let start_col = c;
        let mut gap_end = idx;
        let mut gap_col = c;
        while gap_end < bytes.len() {
            match bytes[gap_end] {
                b' ' => {
                    gap_col += 1;
                    gap_end += 1;
                }
                b'\t' => {
                    gap_col += 4 - (gap_col % 4);
                    gap_end += 1;
                }
                _ => break,
            }
        }
        let gap = gap_col - start_col;
        let after_empty = gap_end == bytes.len();
        let (content_indent, next_cur) = if after_empty || gap > 4 {
            let (next_idx, next_col, pad) = match bytes[idx] {
                b' ' => (idx + 1, c + 1, 0),
                b'\t' => {
                    let step = 4 - (c % 4);
                    (idx + 1, c + step, step - 1)
                }
                _ => unreachable!(),
            };
            (
                indent + marker_len + 1,
                Self {
                    slice: &self.slice[next_idx..],
                    offset: self.offset + next_idx,
                    pad_spaces: pad,
                    col: next_col,
                },
            )
        } else {
            (
                indent + marker_len + gap,
                Self {
                    slice: &self.slice[gap_end..],
                    offset: self.offset + gap_end,
                    pad_spaces: 0,
                    col: gap_col,
                },
            )
        };
        Some((content_indent, next_cur))
    }
}

/// Match currently open containers in exact document order from outermost to innermost.
pub(crate) fn match_containers<'a>(line: &'a str, open: &[Container]) -> (usize, LineCursor<'a>) {
    let mut cur = LineCursor::new(line);
    let mut matched = 0usize;
    for &container in open {
        match container {
            Container::Quote => {
                if let Some(next) = cur.consume_quote() {
                    cur = next;
                    matched += 1;
                } else {
                    break;
                }
            }
            Container::ListItem(req) => {
                if cur.content().is_empty() {
                    cur = LineCursor {
                        slice: "",
                        offset: line.len(),
                        pad_spaces: 0,
                        col: cur.col,
                    };
                    matched += 1;
                } else if let Some(next) = cur.consume_columns(req) {
                    cur = next;
                    matched += 1;
                } else {
                    break;
                }
            }
        }
    }
    (matched, cur)
}

/// Open any nested `Quote` or `ListItem` containers at `cur` in document order.
pub(crate) fn open_containers(mut cur: LineCursor<'_>) -> (Vec<Container>, LineCursor<'_>) {
    let mut opened = Vec::new();
    loop {
        if let Some(next) = cur.consume_quote() {
            opened.push(Container::Quote);
            cur = next;
            continue;
        }
        if let Some((req, next)) = cur.consume_list_item() {
            opened.push(Container::ListItem(req));
            cur = next;
            continue;
        }
        break;
    }
    (opened, cur)
}

/// Parse an opening fenced code block (` ``` ` or `~~~`) at `content` (already
/// trimmed of leading spaces/tabs). Returns `(marker, run_len)`.
pub(crate) fn parse_fence_opener(content: &str) -> Option<(u8, usize)> {
    let marker = *content
        .as_bytes()
        .first()
        .filter(|b| matches!(b, b'`' | b'~'))?;
    let run = content.bytes().take_while(|&b| b == marker).count();
    if run >= 3 && (marker == b'~' || !content[run..].contains('`')) {
        Some((marker, run))
    } else {
        None
    }
}

/// Whether `content` (trimmed of leading spaces/tabs) is a valid closing fence.
pub(crate) fn is_fence_closer(content: &str, marker: u8, count: usize) -> bool {
    let run = content.bytes().take_while(|&b| b == marker).count();
    run >= count && content[run..].trim().is_empty()
}

pub(crate) fn is_table_separator_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || !trimmed.contains('|') || !trimmed.contains('-') {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
}

/// Check whether `next_line` (in the same `containers` without opening deeper
/// containers) is a GFM table separator row.
pub(crate) fn next_line_is_table_separator(next_line: &str, containers: &[Container]) -> bool {
    let (matched, after) = match_containers(next_line, containers);
    if matched != containers.len() {
        return false;
    }
    let (opened, inner) = open_containers(after);
    opened.is_empty() && is_table_separator_line(inner.slice)
}

/// Scan line-by-line inside `opener_containers` for the multiline closing
/// delimiter (`b"$$"` at line end or `b"\\]"`). Aborts if `opener_containers`
/// exits, a fenced code block or GFM table opens (at any nesting level inside
/// the scan), or a nested/mid-line opener appears. Strips only
/// `opener_containers` prefixes from the TeX body so nested formulas match
/// top-level formulas while preserving real comparison operators (`>`).
pub(super) fn find_multiline_display_close(
    markdown: &str,
    body_start: usize,
    delim: &[u8],
    opener_containers: &[Container],
) -> Option<(usize, String)> {
    let len = markdown.len();
    let first_nl_rel = markdown[body_start..].find('\n')?;
    let first_line_rest = markdown[body_start..body_start + first_nl_rel].trim_end_matches('\r');
    if delim == b"\\]" && contains_unescaped_seq(first_line_rest.as_bytes(), b"\\[") {
        return None;
    }

    let opener_depth = opener_containers.len();
    let mut scan_containers = opener_containers.to_vec();
    let mut tex_lines: Vec<&str> = Vec::new();
    tex_lines.push(first_line_rest);

    let mut pos = body_start + first_nl_rel + 1;
    while pos < len {
        let line_end = markdown[pos..].find('\n').map_or(len, |off| pos + off + 1);
        let raw_line = markdown[pos..line_end].trim_end_matches(['\r', '\n']);

        let (opener_matched, opener_cur) = match_containers(raw_line, opener_containers);
        if opener_matched < opener_depth {
            return None;
        }

        let (matched, after_matched) = match_containers(raw_line, &scan_containers);
        scan_containers.truncate(matched.max(opener_depth));

        if after_matched.content().is_empty() {
            tex_lines.push("");
            pos = line_end;
            continue;
        }

        let (opened, inner_cur) = open_containers(after_matched);
        let effective_depth = scan_containers.len() + opened.len();

        if inner_cur.leading_indent() <= 3 && parse_fence_opener(inner_cur.content()).is_some() {
            return None;
        }

        let mut table_containers = scan_containers.clone();
        table_containers.extend(&opened);
        let next_is_sep = line_end < len && {
            let next_end = markdown[line_end..]
                .find('\n')
                .map_or(len, |off| line_end + off + 1);
            let next_line = markdown[line_end..next_end].trim_end_matches(['\r', '\n']);
            next_line_is_table_separator(next_line, &table_containers)
        };
        if is_table_separator_line(inner_cur.slice) || next_is_sep {
            return None;
        }

        if effective_depth == opener_depth {
            let inner = opener_cur.slice;
            let inner_offset = pos + opener_cur.offset;
            let inner_bytes = inner.as_bytes();
            if delim == b"$$" {
                let mut cursor = 0usize;
                while cursor + 2 <= inner_bytes.len() {
                    if inner_bytes[cursor] == b'$' {
                        let run = inner_bytes[cursor..]
                            .iter()
                            .take_while(|&&c| c == b'$')
                            .count();
                        if run == 2 && !is_escaped(inner_bytes, cursor) {
                            let tail = &inner[cursor + 2..];
                            if tail.bytes().all(|b| matches!(b, b' ' | b'\t')) {
                                tex_lines.push(&inner[..cursor]);
                                let tex = tex_lines.join("\n").trim().to_string();
                                return Some((inner_offset + cursor + 2, tex));
                            }
                            return None;
                        }
                        cursor += run;
                        continue;
                    }
                    cursor += 1;
                }
            } else if delim == b"\\]" {
                let mut cursor = 0usize;
                while cursor + 2 <= inner_bytes.len() {
                    if inner_bytes[cursor] == b'\\' && !is_escaped(inner_bytes, cursor) {
                        if inner_bytes[cursor + 1] == b'[' {
                            return None;
                        }
                        if inner_bytes[cursor + 1] == b']' {
                            tex_lines.push(&inner[..cursor]);
                            let tex = tex_lines.join("\n").trim().to_string();
                            return Some((inner_offset + cursor + 2, tex));
                        }
                    }
                    cursor += 1;
                }
            }
        } else {
            scan_containers.extend(opened);
        }

        tex_lines.push(opener_cur.slice);
        pos = line_end;
    }
    None
}

fn contains_unescaped_seq(bytes: &[u8], delim: &[u8]) -> bool {
    let dlen = delim.len();
    let mut pos = 0usize;
    while pos + dlen <= bytes.len() {
        if &bytes[pos..pos + dlen] == delim && !is_escaped(bytes, pos) {
            return true;
        }
        pos += 1;
    }
    false
}
