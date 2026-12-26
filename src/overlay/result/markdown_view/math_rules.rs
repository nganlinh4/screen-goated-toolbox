//! Markdown syntax skippers and inline `$...$` validation rules for `math.rs`.

pub(super) fn starts_list_item(content: &str) -> bool {
    let bytes = content.as_bytes();
    if bytes.len() >= 2
        && matches!(bytes[0], b'-' | b'*' | b'+')
        && matches!(bytes[1], b' ' | b'\t')
    {
        return true;
    }
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    digits > 0
        && digits <= 9
        && bytes.get(digits).is_some_and(|b| matches!(b, b'.' | b')'))
        && bytes
            .get(digits + 1)
            .is_some_and(|b| matches!(b, b' ' | b'\t'))
}

pub(super) fn is_table_separator_line(line: &str) -> bool {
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

pub(super) fn find_unescaped_seq(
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

/// Find unescaped `\]` followed only by optional spaces/tabs before EOL or EOF.
pub(super) fn find_display_bracket_close(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let len = bytes.len();
    let mut pos = start;
    while pos + 2 <= len {
        if bytes[pos] == b'\\' && bytes[pos + 1] == b']' && !is_escaped(bytes, pos) {
            let mut tail = pos + 2;
            while tail < len && matches!(bytes[tail], b' ' | b'\t') {
                tail += 1;
            }
            if tail == len || matches!(bytes[tail], b'\n' | b'\r') {
                return Some((pos, pos + 2));
            }
        }
        pos += 1;
    }
    None
}

/// Inline `$...$` rules:
/// - opening `$` is not preceded by a letter/digit and not followed by whitespace,
/// - stays on one line and inside one table cell, with no `**` inside,
/// - closing `$` is not preceded by whitespace, not `$$`, and not followed by a letter/digit,
/// - body passes `is_valid_inline_dollar_tex` (no non-ASCII letters outside `\text{...}`,
///   balanced delimiters with half-open interval support, no bare prose phrases).
pub(super) fn find_inline_dollar_close(
    markdown: &str,
    open_pos: usize,
    line_is_table: bool,
) -> Option<(usize, usize)> {
    if markdown[..open_pos]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
    {
        return None;
    }
    let bytes = markdown.as_bytes();
    let len = bytes.len();
    let start = open_pos + 1;
    if start >= len || bytes[start].is_ascii_whitespace() {
        return None;
    }

    let mut pos = start;
    while pos < len {
        let b = bytes[pos];
        if b == b'\n' || b == b'\r' {
            return None;
        }
        if b == b'*' && bytes.get(pos + 1) == Some(&b'*') {
            return None;
        }
        if line_is_table && b == b'|' {
            return None;
        }
        if b == b'\\' {
            let next_len = markdown[pos + 1..].chars().next().map_or(0, char::len_utf8);
            pos += 1 + next_len;
            continue;
        }
        if b == b'$' {
            let next_ascii_alnum = bytes.get(pos + 1).is_some_and(u8::is_ascii_alphanumeric);
            if pos == start
                || bytes[pos - 1].is_ascii_whitespace()
                || bytes.get(pos + 1) == Some(&b'$')
                || next_ascii_alnum
            {
                return None;
            }
            let tex = &markdown[start..pos];
            return is_valid_inline_dollar_tex(tex).then_some((pos, pos + 1));
        }
        pos += 1;
    }
    None
}

fn is_valid_inline_dollar_tex(tex: &str) -> bool {
    let bytes = tex.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut brace_depth = 0usize;
    let mut lr_depth = 0usize;
    let mut paren_open = 0usize;
    let mut paren_close = 0usize;
    let mut bracket_open = 0usize;
    let mut bracket_close = 0usize;
    let mut paren_depth = 0usize;
    let mut paren_ever_negative = false;
    let mut combined_depth = 0usize;
    let mut combined_ever_negative = false;
    let mut has_interval_sep = false;
    let mut has_space = false;
    let mut has_strong_math = false;
    let mut has_multi_letter_word = false;
    let mut ascii_word_run = 0usize;

    while i < len {
        let ch = tex[i..].chars().next().unwrap();
        if ch == '\\' {
            has_strong_math = true;
            ascii_word_run = 0;
            if i + 1 >= len {
                break;
            }
            let next = tex[i + 1..].chars().next().unwrap();
            if !next.is_ascii_alphabetic() {
                i += 1 + next.len_utf8();
                continue;
            }
            let name_start = i + 1;
            let mut name_end = name_start;
            while name_end < len && bytes[name_end].is_ascii_alphabetic() {
                name_end += 1;
            }
            let cmd = &tex[name_start..name_end];
            i = name_end;

            if matches!(
                cmd,
                "text" | "textrm" | "textbf" | "textit" | "textsf" | "texttt" | "textnormal"
            ) {
                let Some(after) = skip_braced_group(tex, i) else {
                    return false;
                };
                i = after;
                continue;
            }
            if cmd == "left" {
                let Some(after) = skip_lr_delimiter(tex, i) else {
                    return false;
                };
                lr_depth += 1;
                i = after;
                continue;
            }
            if cmd == "right" {
                let Some(after) = skip_lr_delimiter(tex, i) else {
                    return false;
                };
                if lr_depth == 0 {
                    return false;
                }
                lr_depth -= 1;
                i = after;
                continue;
            }
            continue;
        }

        if !ch.is_ascii() && ch.is_alphabetic() {
            return false;
        }
        if ch.is_ascii_alphabetic() {
            ascii_word_run += 1;
            if ascii_word_run >= 2 {
                has_multi_letter_word = true;
            }
        } else {
            ascii_word_run = 0;
        }
        if ch.is_ascii_whitespace() {
            has_space = true;
        }
        if matches!(ch, '^' | '_' | '=' | '<' | '>' | '{' | '}' | '+' | '*') {
            has_strong_math = true;
        }
        if matches!(ch, ',' | ';') {
            has_interval_sep = true;
        }
        match ch {
            '{' => brace_depth += 1,
            '}' => {
                if brace_depth == 0 {
                    return false;
                }
                brace_depth -= 1;
            }
            '(' => {
                paren_open += 1;
                paren_depth += 1;
                combined_depth += 1;
            }
            ')' => {
                paren_close += 1;
                if paren_depth == 0 {
                    paren_ever_negative = true;
                } else {
                    paren_depth -= 1;
                }
                if combined_depth == 0 {
                    combined_ever_negative = true;
                } else {
                    combined_depth -= 1;
                }
            }
            '[' => {
                bracket_open += 1;
                combined_depth += 1;
            }
            ']' => {
                bracket_close += 1;
                if combined_depth == 0 {
                    combined_ever_negative = true;
                } else {
                    combined_depth -= 1;
                }
            }
            _ => {}
        }
        i += ch.len_utf8();
    }

    if brace_depth != 0 || lr_depth != 0 {
        return false;
    }
    let standard_or_half_open = !combined_ever_negative
        && paren_open + bracket_open == paren_close + bracket_close
        && (paren_open == paren_close || has_interval_sep);
    let french_open_interval = !paren_ever_negative
        && paren_open == paren_close
        && bracket_open == bracket_close
        && bracket_open > 0
        && has_interval_sep;
    if !standard_or_half_open && !french_open_interval {
        return false;
    }
    if has_space && !has_strong_math && has_multi_letter_word {
        return false;
    }
    true
}

fn skip_braced_group(input: &str, mut pos: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    while pos < bytes.len() {
        if bytes[pos] == b'\\' {
            let next_len = input[pos + 1..].chars().next().map_or(0, char::len_utf8);
            pos += 1 + next_len;
            continue;
        }
        if bytes[pos] == b'{' {
            depth += 1;
        } else if bytes[pos] == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(pos + 1);
            }
        }
        pos += 1;
    }
    None
}

fn skip_lr_delimiter(input: &str, mut pos: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if pos >= bytes.len() {
        return None;
    }
    if bytes[pos] == b'\\' {
        pos += 1;
        if pos >= bytes.len() {
            return None;
        }
        let next = input[pos..].chars().next()?;
        if next.is_ascii_alphabetic() {
            while pos < bytes.len() && bytes[pos].is_ascii_alphabetic() {
                pos += 1;
            }
            return Some(pos);
        }
        return Some(pos + next.len_utf8());
    }
    let ch = input[pos..].chars().next()?;
    Some(pos + ch.len_utf8())
}
