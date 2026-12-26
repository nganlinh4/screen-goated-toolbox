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
        let (_, end_col) = advance_ws(self.slice.as_bytes(), 0, self.col);
        self.pad_spaces + (end_col - self.col)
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
        let bytes = self.slice.as_bytes();
        let (mut idx, mut c) = advance_ws(bytes, 0, self.col);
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

    fn consume_list_item(self) -> Option<(usize, bool, Self)> {
        let indent = self.leading_indent();
        if indent > 3 {
            return None;
        }
        let bytes = self.slice.as_bytes();
        let (mut idx, mut c) = advance_ws(bytes, 0, self.col);
        let content = &self.slice[idx..];
        let cbytes = content.as_bytes();
        let (marker_len, is_bullet) = if cbytes
            .first()
            .is_some_and(|b| matches!(b, b'-' | b'*' | b'+'))
        {
            (1, true)
        } else {
            let digits = cbytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 0
                && digits <= 9
                && cbytes.get(digits).is_some_and(|b| matches!(b, b'.' | b')'))
            {
                (digits + 1, false)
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
                is_bullet,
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

        let (gap_end, gap_col) = advance_ws(bytes, idx, c);
        let gap = gap_col - c;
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
        Some((content_indent, is_bullet, next_cur))
    }
}

fn advance_ws(bytes: &[u8], mut idx: usize, mut col: usize) -> (usize, usize) {
    while idx < bytes.len() {
        match bytes[idx] {
            b' ' => {
                col += 1;
                idx += 1;
            }
            b'\t' => {
                col += 4 - (col % 4);
                idx += 1;
            }
            _ => break,
        }
    }
    (idx, col)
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

fn open_containers_classified(mut cur: LineCursor<'_>) -> (Vec<Container>, bool, LineCursor<'_>) {
    let mut opened = Vec::new();
    let mut all_math_ops = true;
    loop {
        if let Some(next) = cur.consume_quote() {
            opened.push(Container::Quote);
            cur = next;
            continue;
        }
        if let Some((req, is_bullet, next)) = cur.consume_list_item() {
            if !is_bullet {
                all_math_ops = false;
            }
            opened.push(Container::ListItem(req));
            cur = next;
            continue;
        }
        break;
    }
    (opened, all_math_ops, cur)
}

/// Open any nested `Quote` or `ListItem` containers at `cur` in document order.
pub(crate) fn open_containers(cur: LineCursor<'_>) -> (Vec<Container>, LineCursor<'_>) {
    let (opened, _, next) = open_containers_classified(cur);
    (opened, next)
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

pub(crate) enum DisplayLineStep<'a> {
    /// Line continues the display math block with `tex_line` (`""` on blank).
    Continue(&'a str),
    /// Line closes the display math block: `tex_prefix` precedes the closing
    /// delimiter, whose end is at `close_end` bytes from `raw_line` start.
    Close {
        tex_prefix: &'a str,
        close_end: usize,
    },
    /// Line aborts the tentative display math block (container exit, nested
    /// fence/table, mid-line `$$`, nested `\[`, or closer belonging to a
    /// different block).
    Abort,
}

enum DelimMatch {
    None,
    Close { close_pos: usize, close_end: usize },
    Abort,
}

/// Shared line-by-line state machine for multiline display math (`$$` / `\[`)
/// used by both `find_multiline_display_close` and `incremental.rs`.
pub(crate) struct MultilineDisplayScan {
    delim: &'static [u8],
    opener_depth: usize,
    containers: Vec<Container>,
    /// Index in `containers` (`>= opener_depth`) of the outermost nested
    /// container that started as a new Markdown block rather than a math
    /// operator continuation.
    first_block_depth: Option<usize>,
    prev_blank: bool,
}

impl MultilineDisplayScan {
    pub(crate) fn new(delim: &'static [u8], opener_containers: &[Container]) -> Self {
        Self {
            delim,
            opener_depth: opener_containers.len(),
            containers: opener_containers.to_vec(),
            first_block_depth: None,
            prev_blank: false,
        }
    }

    pub(crate) fn into_active_containers(self) -> Vec<Container> {
        self.containers
    }

    pub(crate) fn step_line<'a>(
        &mut self,
        raw_line: &'a str,
        next_line: Option<&str>,
    ) -> DisplayLineStep<'a> {
        let (opener_matched, opener_cur) =
            match_containers(raw_line, &self.containers[..self.opener_depth]);
        if opener_matched < self.opener_depth {
            self.containers.truncate(opener_matched);
            self.first_block_depth = None;
            return DisplayLineStep::Abort;
        }

        let (matched, after_matched) = match_containers(raw_line, &self.containers);
        let new_len = matched.max(self.opener_depth);
        self.containers.truncate(new_len);
        if self.first_block_depth.is_some_and(|d| d >= new_len) {
            self.first_block_depth = None;
        }

        if after_matched.content().is_empty() {
            self.prev_blank = true;
            return DisplayLineStep::Continue("");
        }

        let was_blank = self.prev_blank;
        self.prev_blank = false;
        let (opened, all_math_ops, inner_cur) = open_containers_classified(after_matched);
        let effective_depth = self.containers.len() + opened.len();

        if inner_cur.leading_indent() <= 3 && parse_fence_opener(inner_cur.content()).is_some() {
            return DisplayLineStep::Abort;
        }

        let next_is_sep = next_line.is_some_and(|nl| {
            let mut table_containers = self.containers.clone();
            table_containers.extend(opened.iter().copied());
            next_line_is_table_separator(nl, &table_containers)
        });
        if is_table_separator_line(inner_cur.slice) || next_is_sep {
            return DisplayLineStep::Abort;
        }

        match scan_display_delimiter(opener_cur.slice, self.delim) {
            DelimMatch::Abort => return DisplayLineStep::Abort,
            DelimMatch::Close {
                close_pos,
                close_end,
            } => {
                if effective_depth == self.opener_depth {
                    return DisplayLineStep::Close {
                        tex_prefix: &opener_cur.slice[..close_pos],
                        close_end: opener_cur.offset + close_end,
                    };
                }
                let inner_rel_start = inner_cur.offset.saturating_sub(opener_cur.offset);
                let has_operand_before_close = close_pos > inner_rel_start
                    && !opener_cur.slice[inner_rel_start..close_pos]
                        .trim()
                        .is_empty();
                if self.first_block_depth.is_none()
                    && !was_blank
                    && all_math_ops
                    && has_operand_before_close
                {
                    return DisplayLineStep::Close {
                        tex_prefix: &opener_cur.slice[..close_pos],
                        close_end: opener_cur.offset + close_end,
                    };
                }
                return DisplayLineStep::Abort;
            }
            DelimMatch::None => {}
        }

        if !opened.is_empty() {
            let is_block = was_blank || !all_math_ops || inner_cur.content().is_empty();
            if is_block && self.first_block_depth.is_none() {
                self.first_block_depth = Some(self.containers.len());
            }
            self.containers.extend(opened);
        }

        DisplayLineStep::Continue(opener_cur.slice)
    }
}

fn scan_display_delimiter(inner: &str, delim: &[u8]) -> DelimMatch {
    let bytes = inner.as_bytes();
    if delim == b"$$" {
        let mut cursor = 0usize;
        while cursor + 2 <= bytes.len() {
            if bytes[cursor] == b'$' {
                let run = bytes[cursor..].iter().take_while(|&&c| c == b'$').count();
                if run == 2 && !is_escaped(bytes, cursor) {
                    let tail = &inner[cursor + 2..];
                    if tail.bytes().all(|b| matches!(b, b' ' | b'\t')) {
                        return DelimMatch::Close {
                            close_pos: cursor,
                            close_end: cursor + 2,
                        };
                    }
                    return DelimMatch::Abort;
                }
                cursor += run;
                continue;
            }
            cursor += 1;
        }
    } else if delim == b"\\]" {
        let mut cursor = 0usize;
        while cursor + 2 <= bytes.len() {
            if bytes[cursor] == b'\\' && !is_escaped(bytes, cursor) {
                if bytes[cursor + 1] == b'[' {
                    return DelimMatch::Abort;
                }
                if bytes[cursor + 1] == b']' {
                    return DelimMatch::Close {
                        close_pos: cursor,
                        close_end: cursor + 2,
                    };
                }
            }
            cursor += 1;
        }
    }
    DelimMatch::None
}

/// Scan line-by-line inside `opener_containers` for the multiline closing
/// delimiter (`b"$$"` at line end or `b"\\]"`). Aborts if `opener_containers`
/// exits, a fenced code block or GFM table opens (at any nesting level inside
/// the scan), a candidate closer belongs to a different Markdown block, or a
/// nested/mid-line opener appears. Strips only `opener_containers` prefixes
/// from the TeX body so nested formulas match top-level formulas while
/// preserving real comparison operators (`>`).
pub(super) fn find_multiline_display_close(
    markdown: &str,
    body_start: usize,
    delim: &'static [u8],
    opener_containers: &[Container],
) -> Option<(usize, String)> {
    let len = markdown.len();
    let first_nl_rel = markdown[body_start..].find('\n')?;
    let first_line_rest = markdown[body_start..body_start + first_nl_rel].trim_end_matches('\r');
    if delim == b"\\]" && contains_unescaped_seq(first_line_rest.as_bytes(), b"\\[") {
        return None;
    }

    let mut scan = MultilineDisplayScan::new(delim, opener_containers);
    let mut tex_lines: Vec<&str> = vec![first_line_rest];

    let mut pos = body_start + first_nl_rel + 1;
    while pos < len {
        let line_end = markdown[pos..].find('\n').map_or(len, |off| pos + off + 1);
        let raw_line = markdown[pos..line_end].trim_end_matches(['\r', '\n']);
        let next_line = (line_end < len).then(|| {
            let next_end = markdown[line_end..]
                .find('\n')
                .map_or(len, |off| line_end + off + 1);
            markdown[line_end..next_end].trim_end_matches(['\r', '\n'])
        });

        match scan.step_line(raw_line, next_line) {
            DisplayLineStep::Continue(tex_line) => tex_lines.push(tex_line),
            DisplayLineStep::Close {
                tex_prefix,
                close_end,
            } => {
                tex_lines.push(tex_prefix);
                let tex = tex_lines.join("\n").trim().to_string();
                return Some((pos + close_end, tex));
            }
            DisplayLineStep::Abort => return None,
        }
        pos = line_end;
    }
    None
}

pub(crate) fn contains_unescaped_seq(bytes: &[u8], delim: &[u8]) -> bool {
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
