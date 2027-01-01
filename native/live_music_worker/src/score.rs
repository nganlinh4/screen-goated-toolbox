//! What the composer is asked for and what it answers, as its makers defined both.

pub(crate) const TOKENS: usize = 12;
/// The sound tokens of one step of 40 milliseconds.
pub(crate) type Step = [i64; TOKENS];
/// The tokens that describe a style, in the same order as the prompts' meaning.
pub(crate) type Style = [i64; TOKENS];

/// Every sound token is chosen from this many.
pub(crate) const CHOICES: usize = 1_024;
/// What the model's makers use. Higher is more surprising.
pub(crate) const TEMPERATURE: f32 = 1.3;
pub(crate) const BEST_CHOICES: usize = 40;

/// Style tokens, 128 piano keys, drums, and how closely to follow each of the three.
pub(crate) const WISHES: usize = TOKENS + 128 + 1 + 3;
/// Leaves a wish to the model.
const OPEN: i64 = 6;
const WISH_OFFSET: i64 = 7;
/// Where the wish for drums lies, and the one that asks for none.
const DRUMS: usize = TOKENS + 128;
const NO_DRUMS: i64 = WISH_OFFSET;
/// The model's makers follow prompts with 1.6, notes with 2.4 and drums with 4.
const FOLLOW: [i64; 3] = [13, 17, 5];

pub(crate) fn wishes(style: &Style, drums: bool) -> [i64; WISHES] {
    let mut wishes = [OPEN; WISHES];
    for (wish, token) in wishes.iter_mut().zip(style) {
        *wish = token + WISH_OFFSET;
    }
    for (wish, follow) in wishes[WISHES - FOLLOW.len()..].iter_mut().zip(FOLLOW) {
        *wish = follow + WISH_OFFSET;
    }
    if !drums {
        wishes[DRUMS] = NO_DRUMS;
    }
    wishes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_leaves_everything_else_to_the_model() {
        let wishes = wishes(&std::array::from_fn(|index| index as i64), true);
        assert_eq!(wishes[..3], [7, 8, 9]);
        assert!(wishes[TOKENS..=DRUMS].iter().all(|&wish| wish == OPEN));
        assert_eq!(wishes[WISHES - 3..], [20, 24, 12]);
    }

    #[test]
    fn music_without_drums_changes_only_that_wish() {
        let style = [5; TOKENS];
        let (with, mut without) = (wishes(&style, true), wishes(&style, false));
        assert_eq!(without[DRUMS], 7);
        without[DRUMS] = OPEN;
        assert_eq!(with, without);
    }
}
