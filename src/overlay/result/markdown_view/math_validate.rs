//! Content validation rules for `$...$`, `$$...$$`, `\[...\]`, `\(...\)`, and
//! the prose safety net for stray LaTeX math symbol commands.

/// Inline `$...$` rules:
/// - opening `$` is not preceded by an ASCII letter/digit (allows CJK/Hangul
///   characters immediately before `$`, while blocking `29$/tháng`, `100$`),
/// - opening `$` is not followed by ASCII whitespace,
/// - stays on one line and inside one table cell, with no `**` inside,
/// - closing `$` is not preceded by whitespace, not `$$`, and not followed by
///   an ASCII letter/digit (blocks `$HOME/$USER`, `$env:A;$env:B`, `$29...$84`,
///   while allowing non-ASCII particles such as Korean `입니다`/`이며`),
/// - body passes `is_valid_inline_dollar_tex`.
pub(super) fn find_inline_dollar_close(
    markdown: &str,
    open_pos: usize,
    line_is_table: bool,
) -> Option<(usize, usize)> {
    let bytes = markdown.as_bytes();
    if open_pos > 0 && bytes[open_pos - 1].is_ascii_alphanumeric() {
        return None;
    }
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

struct TexSummary {
    valid_structure: bool,
    has_non_ascii_outside_text: bool,
    has_ascii_arrow: bool,
    has_space: bool,
    has_strong_math: bool,
    has_command: bool,
    has_any_math_op: bool,
    has_func_call: bool,
    has_bare_multi_letter_word: bool,
    has_alnum_or_command: bool,
}

fn is_text_group_macro(cmd: &str) -> bool {
    matches!(
        cmd,
        "text"
            | "textrm"
            | "textbf"
            | "textit"
            | "textsf"
            | "texttt"
            | "textnormal"
            | "mathrm"
            | "mathbf"
            | "mathit"
            | "mathsf"
            | "mathtt"
            | "operatorname"
            | "mbox"
            | "hbox"
    )
}

fn analyze_tex(tex: &str) -> TexSummary {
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
    let mut has_non_ascii_outside_text = false;
    let mut has_ascii_arrow = false;
    let mut has_space = false;
    let mut has_strong_math = false;
    let mut has_command = false;
    let mut has_any_math_op = false;
    let mut has_func_call = false;
    let mut has_bare_multi_letter_word = false;
    let mut has_alnum_or_command = false;
    let mut ascii_word_run = 0usize;
    let mut valid = true;

    while i < len {
        let ch = tex[i..].chars().next().unwrap();
        if ch == '\\' {
            has_strong_math = true;
            has_any_math_op = true;
            ascii_word_run = 0;
            if i + 1 >= len {
                break;
            }
            let next = tex[i + 1..].chars().next().unwrap();
            if !next.is_ascii_alphabetic() {
                i += 1 + next.len_utf8();
                continue;
            }
            has_command = true;
            has_alnum_or_command = true;
            let name_start = i + 1;
            let mut name_end = name_start;
            while name_end < len && bytes[name_end].is_ascii_alphabetic() {
                name_end += 1;
            }
            let cmd = &tex[name_start..name_end];
            i = name_end;

            if is_text_group_macro(cmd) {
                let Some(after) = skip_braced_group(tex, i) else {
                    valid = false;
                    break;
                };
                i = after;
                continue;
            }
            if cmd == "left" {
                let Some(after) = skip_lr_delimiter(tex, i) else {
                    valid = false;
                    break;
                };
                lr_depth += 1;
                i = after;
                continue;
            }
            if cmd == "right" {
                let Some(after) = skip_lr_delimiter(tex, i) else {
                    valid = false;
                    break;
                };
                if lr_depth == 0 {
                    valid = false;
                    break;
                }
                lr_depth -= 1;
                i = after;
                continue;
            }
            continue;
        }

        if !ch.is_ascii() && ch.is_alphabetic() {
            has_non_ascii_outside_text = true;
        }
        if ch.is_alphanumeric() {
            has_alnum_or_command = true;
        }
        if ch.is_ascii_alphabetic() {
            ascii_word_run += 1;
            let next_byte = bytes.get(i + 1).copied();
            if !next_byte.is_some_and(|b| b.is_ascii_alphabetic()) {
                if ascii_word_run >= 2 && next_byte != Some(b'(') {
                    has_bare_multi_letter_word = true;
                } else if ascii_word_run == 1 && next_byte == Some(b'(') {
                    has_func_call = true;
                }
            }
        } else {
            ascii_word_run = 0;
        }

        if ch.is_ascii_whitespace() {
            has_space = true;
        }
        if (ch == '-' && bytes.get(i + 1) == Some(&b'>'))
            || (ch == '<' && bytes.get(i + 1) == Some(&b'-'))
        {
            has_ascii_arrow = true;
            i += 2;
            continue;
        }
        if matches!(ch, '^' | '_' | '=' | '<' | '>' | '{' | '}' | '*') {
            has_strong_math = true;
            has_any_math_op = true;
        } else if matches!(
            ch,
            '+' | '-'
                | '/'
                | '~'
                | '≠'
                | '≤'
                | '≥'
                | '×'
                | '÷'
                | '±'
                | '≈'
                | '∑'
                | '∫'
                | '√'
                | '∞'
        ) {
            has_any_math_op = true;
        }
        if matches!(ch, ',' | ';') {
            has_interval_sep = true;
        }
        match ch {
            '{' => brace_depth += 1,
            '}' => {
                if brace_depth == 0 {
                    valid = false;
                    break;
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

    let standard_or_half_open = !combined_ever_negative
        && paren_open + bracket_open == paren_close + bracket_close
        && (paren_open == paren_close || has_interval_sep);
    let french_open_interval = !paren_ever_negative
        && paren_open == paren_close
        && bracket_open == bracket_close
        && bracket_open > 0
        && has_interval_sep;
    let valid_structure = valid
        && brace_depth == 0
        && lr_depth == 0
        && (standard_or_half_open || french_open_interval);

    TexSummary {
        valid_structure,
        has_non_ascii_outside_text,
        has_ascii_arrow,
        has_space,
        has_strong_math,
        has_command,
        has_any_math_op,
        has_func_call,
        has_bare_multi_letter_word,
        has_alnum_or_command,
    }
}

pub(super) fn is_valid_inline_dollar_tex(tex: &str) -> bool {
    if tex.is_empty() || tex.contains("**") {
        return false;
    }
    let s = analyze_tex(tex);
    if !s.valid_structure || s.has_non_ascii_outside_text || s.has_ascii_arrow {
        return false;
    }
    if s.has_space && !s.has_strong_math && s.has_bare_multi_letter_word {
        return false;
    }
    true
}

/// Content check for block `$$...$$` opened at a block prefix.
pub(super) fn is_valid_display_math_tex(tex: &str) -> bool {
    if tex.is_empty() {
        return false;
    }
    let s = analyze_tex(tex);
    s.valid_structure && s.has_alnum_or_command && !s.has_non_ascii_outside_text
}

/// Content check for `\[...\]` and `\(...\)`: distinguishes real math from
/// Markdown bracket/paren escapes like `Dear \[Name\]`, `\[Your Name\]`, and
/// `Gọi \(ngày mai\) nhé`.
pub(super) fn is_valid_backslash_math_tex(tex: &str) -> bool {
    if tex.is_empty() || tex.contains("**") {
        return false;
    }
    let s = analyze_tex(tex);
    if !s.valid_structure || s.has_non_ascii_outside_text || s.has_ascii_arrow {
        return false;
    }
    if s.has_command || s.has_strong_math {
        return true;
    }
    if !s.has_bare_multi_letter_word && (s.has_any_math_op || s.has_func_call) {
        return true;
    }
    false
}

/// Replace stray standalone LaTeX math symbol commands in prose (outside code,
/// links, HTML, and math spans) while preserving Windows paths like `C:\times`.
pub(super) fn prose_math_symbol(
    markdown: &str,
    backslash_pos: usize,
) -> Option<(&'static str, usize)> {
    let bytes = markdown.as_bytes();
    if backslash_pos > 0 {
        let prev = bytes[backslash_pos - 1];
        if prev.is_ascii_alphanumeric() || matches!(prev, b'_' | b':' | b'\\' | b'/') {
            return None;
        }
    }
    let name_start = backslash_pos + 1;
    let mut name_end = name_start;
    while name_end < bytes.len() && bytes[name_end].is_ascii_alphabetic() {
        name_end += 1;
    }
    if name_end == name_start {
        return None;
    }
    if let Some(&next) = bytes.get(name_end)
        && (next.is_ascii_alphanumeric() || matches!(next, b'_' | b'\\' | b'/'))
    {
        return None;
    }
    let sym = match &markdown[name_start..name_end] {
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
    Some((sym, name_end))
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
