//! Splits a prompt into the word pieces the music model was trained with.
//!
//! This is the unigram method of SentencePiece: of all ways to cut a text into known
//! pieces, take the one with the highest total score. Letters without a piece of their own
//! are spelled in bytes.

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{collections::HashMap, path::Path};
use unicode_normalization::UnicodeNormalization as _;

/// The longest prompt the model reads, in word pieces.
pub(crate) const LENGTH: usize = 128;
/// The piece that starts every prompt.
const START: i32 = 1;
/// Stands for a space, and starts every text.
const SPACE: char = '\u{2581}';
/// How much worse an unknown letter is than the worst piece.
const UNKNOWN_PENALTY: f32 = 10.0;

#[derive(Deserialize)]
struct Vocabulary {
    /// The number of the piece that stands for the byte 0. The other bytes follow.
    bytes: i32,
    /// The number of the first ordinary piece. Every entry is a piece and its score.
    first: i32,
    pieces: Vec<(String, f32)>,
}

pub(crate) struct Words {
    bytes: i32,
    pieces: HashMap<String, (i32, f32)>,
    longest: usize,
    unknown: f32,
}

impl Words {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read(path).context("read the music vocabulary")?;
        Self::new(serde_json::from_slice(&text).context("understand the music vocabulary")?)
    }

    fn new(vocabulary: Vocabulary) -> Result<Self> {
        ensure!(
            !vocabulary.pieces.is_empty(),
            "the music vocabulary is empty"
        );
        let scores = vocabulary.pieces.iter().map(|(_, score)| *score);
        let worst = scores.fold(f32::INFINITY, f32::min);
        let lengths = vocabulary
            .pieces
            .iter()
            .map(|(piece, _)| piece.chars().count());
        let longest = lengths.max().unwrap_or(1);
        let pieces = (vocabulary.first..)
            .zip(vocabulary.pieces)
            .map(|(number, (piece, score))| (piece, (number, score)))
            .collect();
        Ok(Self {
            bytes: vocabulary.bytes,
            pieces,
            longest,
            unknown: worst - UNKNOWN_PENALTY,
        })
    }

    /// The pieces of a text as the model reads them.
    pub(crate) fn prompt(&self, text: &str) -> Vec<i32> {
        let mut pieces = self.split(text);
        pieces.insert(0, START);
        pieces.truncate(LENGTH);
        pieces
    }

    fn split(&self, text: &str) -> Vec<i32> {
        let text = tidy(text);
        let starts: Vec<usize> = text
            .char_indices()
            .map(|(start, _)| start)
            .chain([text.len()])
            .collect();
        let letters = starts.len() - 1;
        // The best way to reach each letter: its score, where its last piece starts, and
        // the number of that piece unless it is spelled.
        let mut best: Vec<(f32, usize, Option<i32>)> = vec![(f32::NEG_INFINITY, 0, None); letters];
        best.insert(0, (0.0, 0, None));
        for start in 0..letters {
            let so_far = best[start].0;
            for end in start + 1..=letters.min(start + self.longest) {
                let piece = &text[starts[start]..starts[end]];
                let (number, score) = match self.pieces.get(piece) {
                    Some(&(number, score)) => (Some(number), score),
                    None if end == start + 1 => (None, self.unknown),
                    None => continue,
                };
                if so_far + score > best[end].0 {
                    best[end] = (so_far + score, start, number);
                }
            }
        }
        let mut pieces = Vec::new();
        let mut end = letters;
        while end > 0 {
            let (_, start, number) = best[end];
            match number {
                Some(number) => pieces.push(number),
                None => pieces.extend(
                    text.as_bytes()[starts[start]..starts[end]]
                        .iter()
                        .rev()
                        .map(|&byte| self.bytes + i32::from(byte)),
                ),
            }
            end = start;
        }
        pieces.reverse();
        pieces
    }
}

/// Small letters, one way to write each letter, and one mark before every word.
fn tidy(text: &str) -> String {
    let text: String = text.to_lowercase().nfkc().collect();
    text.split_whitespace()
        .flat_map(|word| std::iter::once(SPACE).chain(word.chars()))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn words() -> Words {
        let pieces = [("\u{2581}", -3.0), ("a", -4.0), ("b", -4.0), ("ab", -5.0)];
        let pieces = pieces.map(|(piece, score)| (piece.to_owned(), score));
        Words::new(Vocabulary {
            bytes: 3,
            first: 259,
            pieces: pieces.into(),
        })
        .unwrap()
    }

    #[test]
    fn the_best_pieces_win_and_spaces_are_marked() {
        assert_eq!(words().split("  AB   a "), [259, 262, 259, 260]);
        assert_eq!(words().split("ba"), [259, 261, 260]);
        assert!(words().split(" \n ").is_empty());
    }

    #[test]
    fn unknown_letters_are_spelled_in_bytes() {
        assert_eq!(words().split("aé"), [259, 260, 3 + 0xc3, 3 + 0xa9]);
    }

    /// `SGT_MUSIC_MODELS` names the packaged models and `SGT_MUSIC_WORDS` a file with
    /// texts and the pieces that SentencePiece itself makes of them.
    #[test]
    #[ignore = "needs the packaged vocabulary"]
    fn real_texts_split_as_sentencepiece_splits_them() {
        let path = |name| std::path::PathBuf::from(std::env::var_os(name).unwrap());
        let words = Words::load(&path("SGT_MUSIC_MODELS").join("vocabulary.json")).unwrap();
        let file = std::fs::read(path("SGT_MUSIC_WORDS")).unwrap();
        let texts: Vec<(String, Vec<i32>)> = serde_json::from_slice(&file).unwrap();
        let wrong: Vec<_> = texts
            .iter()
            .filter(|(text, pieces)| words.split(text) != *pieces)
            .map(|(text, pieces)| (text, pieces, words.split(text)))
            .collect();
        println!("{} texts, {} differ", texts.len(), wrong.len());
        assert!(wrong.is_empty(), "{:#?}", &wrong[..wrong.len().min(5)]);
    }
}
