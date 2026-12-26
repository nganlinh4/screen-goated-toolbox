//! Inline Markdown skippers and same-line delimiter search helpers for `math.rs`.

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

pub(super) fn is_escaped(bytes: &[u8], pos: usize) -> bool {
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
