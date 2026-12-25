//! Replacing a part of a text file and leaving every other byte alone.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

pub(super) fn edit_file(
    path: &Path,
    old_text: &str,
    new_text: &str,
    replace_all: bool,
) -> Result<Value, String> {
    let raw =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let (updated, replacements) = replaced(&raw, old_text, new_text, replace_all)?;
    fs::write(path, updated.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(json!({
        "status": "done",
        "path": path.display().to_string(),
        "replacements": replacements,
        "bytes_written": updated.len(),
    }))
}

/// Lines are compared without regard to how they end, because `read` does not
/// tell. The new text gets the line ends of the place it goes to.
fn replaced(
    raw: &str,
    old_text: &str,
    new_text: &str,
    replace_all: bool,
) -> Result<(String, usize), String> {
    let (text, places) = with_plain_ends(raw);
    let (old_text, _) = with_plain_ends(old_text);
    let (new_text, _) = with_plain_ends(new_text);
    let found: Vec<usize> = text.match_indices(&old_text).map(|(at, _)| at).collect();
    match found.len() {
        0 => return Err("old_text was not found in the file".into()),
        count if count > 1 && !replace_all => {
            return Err(format!(
                "old_text matched {count} times; provide more surrounding context or set replace_all=true"
            ));
        }
        _ => {}
    }
    let mut updated = String::with_capacity(raw.len());
    let mut from = 0;
    for at in &found {
        let (start, end) = (places[*at], places[at + old_text.len()]);
        let line_end = line_end(&raw[start..end]).or_else(|| line_end(raw));
        updated.push_str(&raw[from..start]);
        updated.push_str(&new_text.replace('\n', line_end.unwrap_or("\n")));
        from = end;
    }
    updated.push_str(&raw[from..]);
    Ok((updated, found.len()))
}

/// `raw` with every line ended by `\n` alone, and where each byte of that, and
/// its end, stands in `raw`.
fn with_plain_ends(raw: &str) -> (String, Vec<usize>) {
    let mut text = String::with_capacity(raw.len());
    let mut places = Vec::with_capacity(raw.len() + 1);
    let mut at = 0;
    for (index, line) in raw.split("\r\n").enumerate() {
        if index > 0 {
            text.push('\n');
            places.push(at);
            at += 2;
        }
        text.push_str(line);
        places.extend(at..at + line.len());
        at += line.len();
    }
    places.push(at);
    (text, places)
}

/// How the first line in `text` ends.
fn line_end(text: &str) -> Option<&'static str> {
    let at = text.find('\n')?;
    Some(if text[..at].ends_with('\r') {
        "\r\n"
    } else {
        "\n"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_found_and_keep_their_ends() {
        let raw = "one\r\ntwo\r\nthree\r\n";
        let (updated, count) = replaced(raw, "one\ntwo", "1\n2\n2b", false).unwrap();
        assert_eq!((updated.as_str(), count), ("1\r\n2\r\n2b\r\nthree\r\n", 1));
        let (updated, _) = replaced(raw, "two\n", "", false).unwrap();
        assert_eq!(updated, "one\r\nthree\r\n");
        let (updated, _) = replaced("one\ntwo\n", "one", "1\r\n1b", false).unwrap();
        assert_eq!(updated, "1\n1b\ntwo\n");
    }

    #[test]
    fn mixed_line_ends_outside_the_place_stay() {
        let raw = "a\nb\r\nc\nd\r\n";
        let (updated, _) = replaced(raw, "b\nc", "x\ny", false).unwrap();
        assert_eq!(updated, "a\nx\r\ny\nd\r\n");
    }

    #[test]
    fn several_places_need_to_be_meant() {
        assert!(replaced("a a", "a", "b", false).is_err());
        assert!(replaced("a", "z", "b", true).is_err());
        let (updated, count) = replaced("é a\r\na", "a", "ü", true).unwrap();
        assert_eq!((updated.as_str(), count), ("é ü\r\nü", 2));
    }
}
