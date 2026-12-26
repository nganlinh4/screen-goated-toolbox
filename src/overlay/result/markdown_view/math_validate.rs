//! Content validation rules for `$...$`, `$$...$$`, `\[...\]`, and `\(...\)`.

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
            let s = analyze_tex(tex);
            if !is_valid_inline_dollar_summary(tex, &s) {
                return None;
            }
            // Reject postfix currency-rate closers such as `20$/hr` when the
            // interior has no strong math structure.
            let postfix_rate = !s.has_command
                && !s.has_strong_math
                && bytes[pos - 1].is_ascii_digit()
                && bytes.get(pos + 1) == Some(&b'/')
                && markdown[pos + 2..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphabetic);
            if postfix_rate {
                return None;
            }
            return Some((pos, pos + 1));
        }
        pos += 1;
    }
    None
}

/// Non-ASCII mathematical letters natively rendered by KaTeX in math mode:
/// Greek & Coptic, Letterlike Symbols (`ℝ`, `ℤ`, `ℓ`, ...), and Mathematical
/// Alphanumeric Symbols.
pub(super) fn is_unicode_math_letter(ch: char) -> bool {
    let cp = ch as u32;
    (0x0370..=0x03FF).contains(&cp)
        || (0x2100..=0x214F).contains(&cp)
        || (0x1D400..=0x1D7FF).contains(&cp)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrevToken {
    None,
    SingleLetter,
    Word,
    Number,
    CloseDelim,
    Other,
}

#[derive(Default)]
struct TexSummary {
    valid_structure: bool,
    has_non_ascii_prose: bool,
    has_ascii_arrow: bool,
    has_strong_math: bool,
    has_command: bool,
    has_any_math_op: bool,
    has_func_call: bool,
    has_long_bare_word: bool,
    has_snake_ident: bool,
    has_adjacent_word_pair: bool,
    has_prose_punct: bool,
    has_top_level_comma: bool,
    has_slash_word: bool,
    has_alnum_or_command: bool,
}

impl TexSummary {
    fn base_valid(&self) -> bool {
        self.valid_structure
            && self.has_alnum_or_command
            && !self.has_non_ascii_prose
            && !self.has_ascii_arrow
    }

    fn has_prose_blocker(&self) -> bool {
        self.has_long_bare_word
            || self.has_snake_ident
            || self.has_adjacent_word_pair
            || self.has_prose_punct
    }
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
    let mut bracket_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut paren_ever_negative = false;
    let mut combined_depth = 0usize;
    let mut combined_ever_negative = false;
    let mut has_interval_sep = false;
    let mut s = TexSummary::default();
    let mut prev_token = PrevToken::None;
    let mut prev_was_slash_after_number = false;
    let mut seen_space = false;
    let mut valid = true;

    while i < len {
        let ch = tex[i..].chars().next().unwrap();
        if ch.is_ascii_whitespace() {
            seen_space = true;
            i += 1;
            continue;
        }
        if ch == '\\' {
            s.has_strong_math = true;
            s.has_any_math_op = true;
            prev_token = PrevToken::Other;
            prev_was_slash_after_number = false;
            seen_space = false;
            if i + 1 >= len {
                break;
            }
            let next = tex[i + 1..].chars().next().unwrap();
            if !next.is_ascii_alphabetic() {
                i += 1 + next.len_utf8();
                continue;
            }
            s.has_command = true;
            s.has_alnum_or_command = true;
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

        if ch.is_ascii_alphabetic() {
            let word_start = i;
            while i < len && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word_len = i - word_start;
            s.has_alnum_or_command = true;
            let next_byte = bytes.get(i).copied();
            if next_byte == Some(b'(') {
                s.has_func_call = true;
                prev_token = PrevToken::Other;
            } else if word_len >= 2 {
                if prev_was_slash_after_number {
                    s.has_slash_word = true;
                }
                if seen_space
                    && matches!(
                        prev_token,
                        PrevToken::Word | PrevToken::Number | PrevToken::SingleLetter
                    )
                {
                    s.has_adjacent_word_pair = true;
                }
                if word_len >= 3 {
                    s.has_long_bare_word = true;
                }
                prev_token = PrevToken::Word;
            } else {
                prev_token = PrevToken::SingleLetter;
            }
            prev_was_slash_after_number = false;
            seen_space = false;
            continue;
        }

        if ch.is_ascii_digit() {
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            s.has_alnum_or_command = true;
            if seen_space && prev_token == PrevToken::Word {
                s.has_adjacent_word_pair = true;
            }
            prev_token = PrevToken::Number;
            prev_was_slash_after_number = false;
            seen_space = false;
            continue;
        }

        if !ch.is_ascii() && ch.is_alphabetic() {
            s.has_alnum_or_command = true;
            if is_unicode_math_letter(ch) {
                prev_token = PrevToken::SingleLetter;
            } else {
                s.has_non_ascii_prose = true;
                prev_token = PrevToken::Word;
            }
            prev_was_slash_after_number = false;
            seen_space = false;
            i += ch.len_utf8();
            continue;
        }

        if ch.is_alphanumeric() {
            s.has_alnum_or_command = true;
        }

        let is_right_arrow = ch == '-' && bytes.get(i + 1) == Some(&b'>');
        // Distinguish ASCII left-arrow (`35 <- 50`) from compact inequality with
        // unary minus (`x<-2`, `x<-y`, `x<-(a+b)`).
        let is_left_arrow = ch == '<'
            && bytes.get(i + 1) == Some(&b'-')
            && bytes.get(i + 2).is_none_or(u8::is_ascii_whitespace);
        if is_right_arrow || is_left_arrow {
            s.has_ascii_arrow = true;
            prev_token = PrevToken::Other;
            prev_was_slash_after_number = false;
            seen_space = false;
            i += 2;
            continue;
        }

        if ch == '!' {
            if !seen_space
                && matches!(
                    prev_token,
                    PrevToken::SingleLetter | PrevToken::Number | PrevToken::CloseDelim
                )
            {
                s.has_any_math_op = true;
                prev_token = PrevToken::CloseDelim;
            } else {
                s.has_prose_punct = true;
                prev_token = PrevToken::Other;
            }
            prev_was_slash_after_number = false;
            seen_space = false;
            i += 1;
            continue;
        }

        if ch == '_' {
            let next = bytes.get(i + 1).copied();
            let braced_sub = next == Some(b'{');
            let multi_after = next.is_some_and(|b| b.is_ascii_alphabetic())
                && bytes.get(i + 2).is_some_and(|b| b.is_ascii_alphabetic());
            let word_before = !seen_space && prev_token == PrevToken::Word;
            if braced_sub || (!word_before && !multi_after) {
                s.has_strong_math = true;
                s.has_any_math_op = true;
            } else {
                s.has_snake_ident = true;
            }
            prev_token = PrevToken::Other;
            prev_was_slash_after_number = false;
            seen_space = false;
            i += 1;
            continue;
        }

        if matches!(ch, '^' | '=' | '<' | '>' | '{' | '}' | '*') {
            s.has_strong_math = true;
            s.has_any_math_op = true;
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
            s.has_any_math_op = true;
        } else if matches!(ch, '"' | '?' | ':') {
            s.has_prose_punct = true;
        }
        if matches!(ch, ',' | ';') {
            has_interval_sep = true;
            if ch == ',' && brace_depth == 0 && paren_depth == 0 && bracket_depth == 0 {
                s.has_top_level_comma = true;
            }
        }
        let slash_after_number = ch == '/' && prev_token == PrevToken::Number;
        let mut closed_delim = false;
        match ch {
            '{' => brace_depth += 1,
            '}' => {
                if brace_depth == 0 {
                    valid = false;
                    break;
                }
                brace_depth -= 1;
                closed_delim = true;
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
                closed_delim = true;
            }
            '[' => {
                bracket_open += 1;
                bracket_depth += 1;
                combined_depth += 1;
            }
            ']' => {
                bracket_close += 1;
                bracket_depth = bracket_depth.saturating_sub(1);
                if combined_depth == 0 {
                    combined_ever_negative = true;
                } else {
                    combined_depth -= 1;
                }
                closed_delim = true;
            }
            _ => {}
        }
        prev_token = if closed_delim {
            PrevToken::CloseDelim
        } else {
            PrevToken::Other
        };
        prev_was_slash_after_number = slash_after_number;
        seen_space = false;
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
    s.valid_structure = valid
        && brace_depth == 0
        && lr_depth == 0
        && (standard_or_half_open || french_open_interval);
    s
}

/// Matches a single variable or number*variable monomial (`x`, `-x`, `2x`,
/// `2 x`, `3.5y`, `π`, `2π`, `α`), excluding bare numbers (`1`) and words (`Name`).
fn is_single_var_or_monomial(tex: &str) -> bool {
    let mut rest = tex.trim();
    if let Some(after) = rest.strip_prefix(['+', '-', '−']) {
        rest = after.trim_start();
    }
    let bytes = rest.as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_digit) {
        let mut pos = 0usize;
        while pos < bytes.len()
            && (bytes[pos].is_ascii_digit() || matches!(bytes[pos], b'.' | b','))
        {
            pos += 1;
        }
        rest = rest[pos..].trim_start();
    }
    let mut chars = rest.chars();
    let Some(ch) = chars.next() else {
        return false;
    };
    chars.next().is_none() && (ch.is_ascii_alphabetic() || is_unicode_math_letter(ch))
}

fn is_valid_inline_dollar_summary(tex: &str, s: &TexSummary) -> bool {
    if tex.is_empty() || tex.contains("**") || !s.base_valid() {
        return false;
    }
    if s.has_command || s.has_strong_math {
        return true;
    }
    if s.has_prose_blocker() {
        return false;
    }
    !(s.has_slash_word && s.has_top_level_comma)
}

pub(super) fn is_valid_inline_dollar_tex(tex: &str) -> bool {
    if tex.is_empty() || tex.contains("**") {
        return false;
    }
    is_valid_inline_dollar_summary(tex, &analyze_tex(tex))
}

/// Content check for block `$$...$$` opened at a non-table block prefix.
pub(super) fn is_valid_display_math_tex(tex: &str) -> bool {
    if tex.is_empty() {
        return false;
    }
    let s = analyze_tex(tex);
    s.base_valid() && (s.has_command || s.has_strong_math || !s.has_prose_blocker())
}

/// Content check for `\[...\]` and `\(...\)`: separates real math (`\(x\)`,
/// `\(2x\)`, `\[α^2 + β^2 = γ^2\]`, `\[ x = 1 \]`) from Markdown escapes
/// (`Dear \[Name\]`, `\[Your Name\]`, `\[order_id\]`, `Gọi \(ngày mai\) nhé`).
pub(super) fn is_valid_backslash_math_tex(tex: &str) -> bool {
    if tex.is_empty() || tex.contains("**") {
        return false;
    }
    let s = analyze_tex(tex);
    if !s.base_valid() {
        return false;
    }
    if s.has_command || s.has_strong_math {
        return true;
    }
    !s.has_prose_blocker()
        && (s.has_any_math_op || s.has_func_call || is_single_var_or_monomial(tex))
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
