//! The characters a reader can write, in the order of its model's output. The blank and
//! the space are not part of them.

use super::catalog::{self, ReaderSpec};
use anyhow::{Context, Result};
use std::path::Path;

/// The dictionary file a catalog names for this reader: PaddleOCR's own configuration, or
/// plain text with one character per line.
pub(super) fn configured(root: &Path, spec: &ReaderSpec) -> Result<Option<Vec<String>>> {
    let Some(config) = &spec.config else {
        return Ok(None);
    };
    let file = catalog::file(root, config)?;
    let content = std::fs::read_to_string(&file)?;
    if file.extension().is_some_and(|extension| extension == "txt") {
        return Ok(Some(one_per_line(&content)));
    }
    of_configuration(&content).map(Some)
}

/// The dictionary inside the model file itself.
pub(super) fn of_model(model: &Path) -> Result<Vec<String>> {
    super::metadata::entry(model, "character")?
        .map(|content| one_per_line(&content))
        .context("reader model is missing its character dictionary")
}

fn one_per_line(content: &str) -> Vec<String> {
    content.lines().map(usual).collect()
}

fn of_configuration(content: &str) -> Result<Vec<String>> {
    let value: serde_yaml::Value = serde_yaml::from_str(content)?;
    value["PostProcess"]["character_dict"]
        .as_sequence()
        .context("missing reader dictionary")?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(usual)
                .context("invalid dictionary token")
        })
        .collect()
}

/// Unicode has a second code point for three letters, meant for units. People write and
/// search for the letters, and two readers must agree on what the same letter is.
fn usual(token: &str) -> String {
    let letters = token.chars().map(|character| match character {
        '\u{2126}' => '\u{03A9}',
        '\u{212A}' => 'K',
        '\u{212B}' => '\u{00C5}',
        other => other,
    });
    letters.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_file_kinds_keep_the_order_and_every_entry() {
        let expected = ["a", "ế", "#", "1"];
        assert_eq!(one_per_line("a\nế\n#\r\n1\n"), expected);
        let configuration = "PostProcess:\n  character_dict: [a, ế, '#', '1']\n";
        assert_eq!(of_configuration(configuration).unwrap(), expected);
        assert!(of_configuration("PostProcess: {}").is_err());
    }

    #[test]
    fn unit_signs_become_the_letters_people_write() {
        assert_eq!(
            one_per_line("\u{2126}\n\u{212A}\n\u{212B}"),
            ["Ω", "K", "Å"]
        );
    }
}
