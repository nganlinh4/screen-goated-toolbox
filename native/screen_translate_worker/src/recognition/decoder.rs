//! Turns the scores of a reader model into text.

use anyhow::{Context, Result, bail};
use sgt_screen_text_detector_protocol::MAX_REGION_TEXT_BYTES;

/// One character of a line, how sure the reader was, and where it stands: 0 is the left
/// end of the line and 1 the right end.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seen {
    pub character: String,
    pub score: f32,
    pub at: f32,
}

pub(super) fn text(seen: &[Seen]) -> String {
    seen.iter().map(|one| one.character.as_str()).collect()
}

#[derive(Clone)]
pub(super) struct Decoder {
    previous: usize,
    bytes: usize,
    pub seen: Vec<Seen>,
}

impl Default for Decoder {
    fn default() -> Self {
        Self {
            previous: usize::MAX,
            bytes: 0,
            seen: Vec::new(),
        }
    }
}

impl Decoder {
    pub fn push(&mut self, row: &[f32], at: f32, characters: &[String]) -> Result<()> {
        if row.len() != characters.len() || row.iter().any(|score| !score.is_finite()) {
            bail!("reader returned invalid scores");
        }
        let (index, &score) = row
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .context("reader returned an empty timestep")?;
        self.token(index, score, at, characters)
    }

    pub fn token(
        &mut self,
        index: usize,
        score: f32,
        at: f32,
        characters: &[String],
    ) -> Result<()> {
        let character = characters
            .get(index)
            .context("reader token exceeds dictionary")?;
        if index != 0 && index != self.previous {
            self.bytes += character.len();
            if self.bytes > MAX_REGION_TEXT_BYTES || character.contains('\0') {
                bail!("reader output exceeds the text contract");
            }
            self.seen.push(Seen {
                character: character.clone(),
                score,
                at,
            });
        } else if index != 0
            && let Some(last) = self.seen.last_mut()
        {
            last.score = last.score.max(score);
        }
        self.previous = index;
        Ok(())
    }
}

pub(super) fn reverse_directional(text: &str) -> String {
    let mut groups = Vec::new();
    let mut run = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric()
            || matches!(character, ' ' | ':' | '*' | '.' | '/' | '%' | '+' | '-')
        {
            run.push(character);
        } else {
            if !run.is_empty() {
                groups.push(std::mem::take(&mut run));
            }
            groups.push(character.to_string());
        }
    }
    if !run.is_empty() {
        groups.push(run);
    }
    groups.into_iter().rev().collect()
}

#[cfg(test)]
fn decode(scores: &[f32], characters: &[String]) -> Result<String> {
    if characters.is_empty() || !scores.len().is_multiple_of(characters.len()) {
        bail!("reader output does not match its dictionary");
    }
    let mut decoder = Decoder::default();
    for row in scores.chunks_exact(characters.len()) {
        decoder.push(row, 0.0, characters)?;
    }
    Ok(text(&decoder.seen).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blank_separates_repeated_characters_without_a_confidence_gate() {
        let characters = vec!["".into(), "a".into(), "b".into()];
        assert_eq!(
            decode(
                &[0.1, 0.2, 0.1, 0.1, 0.2, 0.1, 0.3, 0.2, 0.1, 0.1, 0.2, 0.1],
                &characters
            )
            .unwrap(),
            "aa"
        );
    }
    #[test]
    fn invalid_output_fails_instead_of_assigning_text() {
        let characters = vec!["".into(), "x".into()];
        assert!(decode(&[0.0], &characters).is_err());
        assert!(decode(&[0.0, f32::NAN], &characters).is_err());
        assert_eq!(decode(&[1.0, 0.0], &characters).unwrap(), "");
    }

    #[test]
    fn decoder_continues_across_windows_without_text_deduplication() {
        let characters = vec!["".into(), "a".into()];
        let mut decoder = Decoder::default();
        decoder.push(&[0.0, 0.6], 0.1, &characters).unwrap();
        decoder.push(&[0.0, 0.9], 0.2, &characters).unwrap();
        assert_eq!(text(&decoder.seen), "a");
        assert_eq!((decoder.seen[0].score, decoder.seen[0].at), (0.9, 0.1));
        decoder.push(&[1.0, 0.0], 0.3, &characters).unwrap();
        decoder.push(&[0.0, 1.0], 0.4, &characters).unwrap();
        assert_eq!(text(&decoder.seen), "aa");
    }
}
