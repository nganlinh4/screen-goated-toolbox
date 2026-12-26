//! Markdown block/inline skippers and delimiter search helpers for `math.rs`.

pub(super) fn visual_indent(line: &str) -> usize {
    let mut col = 0usize;
    for b in line.bytes() {
        match b {
            b' ' => col += 1,
            b'\t' => col += 4 - (col % 4),
            _ => break,
        }
    }
    col
}

/// Strip leading CommonMark blockquote markers (`>` with 0..=3 leading spaces
/// and one optional following space), returning `(quote_depth, inner_slice)`.
pub(crate) fn strip_quote_prefix(line: &str) -> (usize, &str) {
    strip_up_to_quote_prefixes(line, usize::MAX)
}

/// Strip at most `max_depth` leading CommonMark blockquote markers, preserving
/// any further `>` characters (such as real mathematical comparison operators).
pub(super) fn strip_up_to_quote_prefixes(mut line: &str, max_depth: usize) -> (usize, &str) {
    let mut depth = 0usize;
    while depth < max_depth {
        let bytes = line.as_bytes();
        let mut spaces = 0usize;
        while spaces < bytes.len() && spaces < 3 && bytes[spaces] == b' ' {
            spaces += 1;
        }
        if bytes.get(spaces) == Some(&b'>') {
            depth += 1;
            let after = spaces + 1;
            if bytes.get(after) == Some(&b' ') {
                line = &line[after + 1..];
            } else {
                line = &line[after..];
            }
        } else {
            break;
        }
    }
    (depth, line)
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

/// Whether `content` (trimmed of leading spaces/tabs) is a valid closing fence
/// for `(marker, count)`.
pub(crate) fn is_fence_closer(content: &str, marker: u8, count: usize) -> bool {
    let run = content.bytes().take_while(|&b| b == marker).count();
    run >= count && content[run..].trim().is_empty()
}

/// If `line` opens a CommonMark list item at `marker_indent`, return
/// `(content_indent, rest_after_marker_and_spaces)`.
pub(crate) fn list_item_content_indent(line: &str, marker_indent: usize) -> Option<(usize, &str)> {
    let content = line.trim_start_matches([' ', '\t']);
    let bytes = content.as_bytes();
    let marker_len = if bytes
        .first()
        .is_some_and(|b| matches!(b, b'-' | b'*' | b'+'))
    {
        1
    } else {
        let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && digits <= 9 && bytes.get(digits).is_some_and(|b| matches!(b, b'.' | b')'))
        {
            digits + 1
        } else {
            return None;
        }
    };
    let rest = &content[marker_len..];
    if rest.is_empty() {
        return Some((marker_indent + marker_len + 1, ""));
    }
    if !rest
        .bytes()
        .next()
        .is_some_and(|b| matches!(b, b' ' | b'\t'))
    {
        return None;
    }
    let mut col = marker_indent + marker_len;
    let start_col = col;
    for b in rest.bytes() {
        match b {
            b' ' => col += 1,
            b'\t' => col += 4 - (col % 4),
            _ => break,
        }
    }
    let after = rest.trim_start_matches([' ', '\t']);
    let gap = col - start_col;
    let indent = if after.is_empty() || gap > 4 {
        start_col + 1
    } else {
        col
    };
    Some((indent, after))
}

/// Whether `prefix` (the slice from line start up to a delimiter) contains only
/// indentation, blockquote markers (`>`), and/or list item markers (`- `, `1. `).
pub(crate) fn at_block_prefix(mut prefix: &str) -> bool {
    loop {
        prefix = prefix.trim_start_matches([' ', '\t']);
        if prefix.is_empty() {
            return true;
        }
        if let Some(after) = prefix.strip_prefix('>') {
            prefix = after;
            continue;
        }
        let bytes = prefix.as_bytes();
        if bytes
            .first()
            .is_some_and(|b| matches!(b, b'-' | b'*' | b'+'))
            && bytes.get(1).is_some_and(|b| matches!(b, b' ' | b'\t'))
        {
            prefix = &prefix[2..];
            continue;
        }
        let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0
            && digits <= 9
            && bytes.get(digits).is_some_and(|b| matches!(b, b'.' | b')'))
            && bytes
                .get(digits + 1)
                .is_some_and(|b| matches!(b, b' ' | b'\t'))
        {
            prefix = &prefix[digits + 2..];
            continue;
        }
        return false;
    }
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

pub(super) fn is_link_reference_definition(content: &str) -> bool {
    let bytes = content.as_bytes();
    if bytes.first() != Some(&b'[') {
        return false;
    }
    let mut i = 1usize;
    let mut has_label_char = false;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            has_label_char = true;
            i += 2;
            continue;
        }
        if bytes[i] == b'[' {
            return false;
        }
        if bytes[i] == b']' {
            return has_label_char && bytes.get(i + 1) == Some(&b':');
        }
        if !bytes[i].is_ascii_whitespace() {
            has_label_char = true;
        }
        i += 1;
    }
    false
}

pub(super) fn find_link_dest_close(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    let mut pos = start;
    let mut paren_depth = 1usize;
    let mut in_angle = false;
    let mut quote: Option<u8> = None;

    while pos < len {
        if has_blank_line(bytes, pos) {
            return None;
        }
        let b = bytes[pos];
        if b == b'\\' {
            pos += 2;
            continue;
        }
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            pos += 1;
            continue;
        }
        if in_angle {
            if b == b'\n' || b == b'<' {
                return None;
            }
            if b == b'>' {
                in_angle = false;
            }
            pos += 1;
            continue;
        }
        match b {
            b'<' if pos == start || bytes[pos - 1].is_ascii_whitespace() => in_angle = true,
            b'"' | b'\'' => quote = Some(b),
            b'(' => paren_depth += 1,
            b')' => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    return Some(pos + 1);
                }
            }
            _ => {}
        }
        pos += 1;
    }
    None
}

pub(super) fn find_html_or_autolink_end(markdown: &str, start: usize) -> Option<usize> {
    let rest = &markdown[start..];
    if let Some(after_open) = rest.strip_prefix("<!--") {
        let close = after_open.find("-->")?;
        return Some(start + 4 + close + 3);
    }
    let bytes = markdown.as_bytes();
    let len = bytes.len();
    let second = *bytes.get(start + 1)?;

    // Autolink: `<scheme:...>` or `<user@host>` with no spaces or `<`.
    if second.is_ascii_alphabetic() {
        let mut pos = start + 1;
        let mut has_colon_or_at = false;
        while pos < len {
            let b = bytes[pos];
            if b == b'>' {
                if has_colon_or_at && pos > start + 2 {
                    return Some(pos + 1);
                }
                break;
            }
            if b.is_ascii_whitespace() || b == b'<' {
                break;
            }
            if (b == b':' && pos >= start + 3) || b == b'@' {
                has_colon_or_at = true;
            }
            pos += 1;
        }
    }

    // Closing HTML tag: `</tagname\s*>`
    if second == b'/' {
        let mut pos = start + 2;
        if pos >= len || !bytes[pos].is_ascii_alphabetic() {
            return None;
        }
        while pos < len && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'-') {
            pos += 1;
        }
        while pos < len && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n') {
            if has_blank_line(bytes, pos) {
                return None;
            }
            pos += 1;
        }
        return (bytes.get(pos) == Some(&b'>')).then_some(pos + 1);
    }

    // Opening HTML tag per CommonMark: `<tagname (ws attrname (= val)?)* ws? /?>`
    if !second.is_ascii_alphabetic() {
        return None;
    }
    let mut pos = start + 2;
    while pos < len && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'-') {
        pos += 1;
    }
    loop {
        let ws_start = pos;
        while pos < len && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n') {
            if has_blank_line(bytes, pos) {
                return None;
            }
            pos += 1;
        }
        if pos >= len {
            return None;
        }
        if bytes[pos] == b'>' {
            return Some(pos + 1);
        }
        if bytes[pos] == b'/' && bytes.get(pos + 1) == Some(&b'>') {
            return Some(pos + 2);
        }
        if pos == ws_start {
            return None;
        }
        if !(bytes[pos].is_ascii_alphabetic() || matches!(bytes[pos], b'_' | b':')) {
            return None;
        }
        pos += 1;
        while pos < len
            && (bytes[pos].is_ascii_alphanumeric()
                || matches!(bytes[pos], b'_' | b'.' | b':' | b'-'))
        {
            pos += 1;
        }
        let after_name = pos;
        while pos < len && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n') {
            if has_blank_line(bytes, pos) {
                return None;
            }
            pos += 1;
        }
        if bytes.get(pos) != Some(&b'=') {
            pos = after_name;
            continue;
        }
        pos += 1;
        while pos < len && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n') {
            if has_blank_line(bytes, pos) {
                return None;
            }
            pos += 1;
        }
        if pos >= len {
            return None;
        }
        match bytes[pos] {
            b'"' | b'\'' => {
                let quote = bytes[pos];
                pos += 1;
                while pos < len && bytes[pos] != quote {
                    if has_blank_line(bytes, pos) {
                        return None;
                    }
                    pos += 1;
                }
                if pos >= len {
                    return None;
                }
                pos += 1;
            }
            _ => {
                let val_start = pos;
                while pos < len
                    && !bytes[pos].is_ascii_whitespace()
                    && !matches!(bytes[pos], b'"' | b'\'' | b'=' | b'<' | b'>' | b'`')
                {
                    pos += 1;
                }
                if pos == val_start {
                    return None;
                }
            }
        }
    }
}

pub(super) fn find_closing_ticks(bytes: &[u8], mut pos: usize, ticks: usize) -> Option<usize> {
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

/// Scan line-by-line inside the originating Markdown container
/// (`open_quote_depth`, `open_list_base`) for the multiline closing delimiter
/// (`b"$$"` at line end or `b"\\]"`). Aborts if the container ends, a fenced
/// code block or GFM table begins, or a nested/mid-line opener appears.
/// Strips only the enclosing blockquote prefixes (`open_quote_depth`) from the
/// returned TeX body while returning the byte offset in `markdown` immediately
/// after the closing delimiter.
pub(super) fn find_multiline_display_close(
    markdown: &str,
    body_start: usize,
    delim: &[u8],
    open_quote_depth: usize,
    open_list_base: usize,
) -> Option<(usize, String)> {
    let len = markdown.len();
    let first_nl_rel = markdown[body_start..].find('\n')?;
    let first_line_rest = markdown[body_start..body_start + first_nl_rel].trim_end_matches('\r');
    if delim == b"\\]" && contains_unescaped_seq(first_line_rest.as_bytes(), b"\\[") {
        return None;
    }

    let mut tex_lines: Vec<&str> = Vec::new();
    tex_lines.push(first_line_rest);

    let mut pos = body_start + first_nl_rel + 1;
    while pos < len {
        let line_end = markdown[pos..].find('\n').map_or(len, |off| pos + off + 1);
        let raw_line = markdown[pos..line_end].trim_end_matches(['\r', '\n']);

        let (stripped_qd, inner) = strip_up_to_quote_prefixes(raw_line, open_quote_depth);
        if stripped_qd < open_quote_depth {
            return None;
        }
        let inner_offset = pos + (raw_line.len() - inner.len());
        let (extra_qd, full_inner) = strip_quote_prefix(inner);
        let line_qd = stripped_qd + extra_qd;
        let vis = visual_indent(inner);
        let content = inner.trim_start_matches([' ', '\t']);

        if !content.is_empty() && vis < open_list_base {
            return None;
        }
        if vis <= open_list_base + 3 && parse_fence_opener(content).is_some() {
            return None;
        }

        let next_line_is_sep = line_end < len && {
            let next_end = markdown[line_end..]
                .find('\n')
                .map_or(len, |off| line_end + off + 1);
            let next_line = markdown[line_end..next_end].trim_end_matches(['\r', '\n']);
            let (next_qd, next_full) = strip_quote_prefix(next_line);
            next_qd == line_qd && is_table_separator_line(next_full)
        };
        if is_table_separator_line(full_inner) || next_line_is_sep {
            return None;
        }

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

        tex_lines.push(inner);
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

/// Find unescaped `delim` on the same line (and inside the same table cell).
/// For `$$`, only matches an exact run of two `$` characters so `$$$` is never
/// split into `$$` + `$`.
pub(super) fn find_same_line_seq(
    bytes: &[u8],
    start: usize,
    delim: &[u8],
    line_is_table: bool,
) -> Option<(usize, usize)> {
    let len = bytes.len();
    let dlen = delim.len();
    let mut pos = start;
    while pos + dlen <= len {
        let b = bytes[pos];
        if b == b'\n' || b == b'\r' {
            return None;
        }
        if line_is_table && b == b'|' && !is_escaped(bytes, pos) {
            return None;
        }
        if delim == b"$$" && b == b'$' {
            let run = bytes[pos..].iter().take_while(|&&c| c == b'$').count();
            if run == 2 && !is_escaped(bytes, pos) {
                return Some((pos, pos + 2));
            }
            pos += run;
            continue;
        }
        if &bytes[pos..pos + dlen] == delim && !is_escaped(bytes, pos) {
            return Some((pos, pos + dlen));
        }
        pos += 1;
    }
    None
}
