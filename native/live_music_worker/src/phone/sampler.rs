//! Chooses the 12 tokens of a step, one after the other.

use super::{
    composer,
    layers::{Feed, Hands, Look, WIDTH},
    math::{self, LayerNorm},
    matrix::Matrix,
    rows::Rows,
    tables::Tables,
};
use crate::{
    chance::Chance,
    score::{BEST_CHOICES, CHOICES, Step, TEMPERATURE, TOKENS},
};
use anyhow::Result;

const LAYERS: usize = 2;
const HEADS: usize = 6;
const SIZE: usize = HEADS * WIDTH;
/// No score is larger than this.
const LIMIT: f32 = 30.0;
/// The first tokens have a meaning of their own, and each of the 12 has its own after them.
const FIRST_TOKEN: usize = 6;

pub(super) struct Sampler {
    adapt: Matrix,
    layers: Vec<(Look, Feed)>,
    norm: LayerNorm,
    choices: Vec<Matrix>,
    chance: Chance,
}

impl Sampler {
    pub(super) fn load(tables: &Tables) -> Result<Self> {
        let layer = |layer| {
            let name = |part| format!("sampler.{layer}.{part}");
            let look = Look::load(tables, &name("look"), SIZE, HEADS, TOKENS)?;
            Ok((look, Feed::load(tables, &name("feed"), SIZE)?))
        };
        let choice = |level| tables.matrix(&format!("sampler.choose.{level}"), SIZE, CHOICES);
        Ok(Self {
            adapt: tables.matrix("sampler.adapt", composer::SIZE, SIZE)?,
            layers: (0..LAYERS).map(layer).collect::<Result<_>>()?,
            norm: LayerNorm {
                scale: tables.sized("sampler.scale", SIZE)?,
                bias: tables.sized("sampler.bias", SIZE)?,
            },
            choices: (0..TOKENS).map(choice).collect::<Result<_>>()?,
            chance: Chance::new(),
        })
    }

    pub(super) fn choose(
        &mut self,
        hands: &mut Hands,
        notes: &Rows,
        heard: &[f32; composer::SIZE],
    ) -> Result<Step> {
        let mut noise = [0.0; CHOICES];
        let mut tokens = [0; TOKENS];
        let mut last = *heard;
        for (level, chosen) in tokens.iter_mut().enumerate() {
            let scores = self.score(hands, level, &last);
            self.chance.fill(&mut noise);
            let token = FIRST_TOKEN + level * CHOICES + draw(&scores, &noise);
            last.fill(0.0);
            notes.add(token, 1.0, &mut last)?;
            *chosen = token as i64;
        }
        Ok(tokens)
    }

    /// How well each choice fits at this level, after everything chosen before.
    pub(super) fn score(
        &mut self,
        hands: &mut Hands,
        level: usize,
        last: &[f32],
    ) -> [f32; CHOICES] {
        let mut state = [0.0; SIZE];
        hands.multiply(&self.adapt, last, &mut state);
        for (look, feed) in &mut self.layers {
            look.apply(hands, &mut state, level, level + 1);
            feed.apply(hands, &mut state);
        }
        let (mut even, mut scores) = ([0.0; SIZE], [0.0; CHOICES]);
        self.norm.apply(&state, &mut even);
        let limit = |score| math::soft_limit(score, LIMIT);
        hands.multiply_and(&self.choices[level], &even, &mut scores, limit);
        scores
    }
}

/// A fair draw between the best choices.
fn draw(scores: &[f32; CHOICES], noise: &[f32; CHOICES]) -> usize {
    let mut sorted = *scores;
    let (_, &mut worst, _) = sorted.select_nth_unstable_by(BEST_CHOICES - 1, |a, b| b.total_cmp(a));
    let lucky = |choice: usize| scores[choice] + noise[choice] * TEMPERATURE;
    (0..CHOICES)
        .filter(|&choice| scores[choice] >= worst)
        .max_by(|&a, &b| lucky(a).total_cmp(&lucky(b)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_best_choices_can_be_drawn() {
        let scores: [f32; CHOICES] = std::array::from_fn(|choice| (choice % 512) as f32 / 1e4);
        let mut noise = [0.0; CHOICES];
        let mut chance = Chance::new();
        let mut drawn = std::collections::HashSet::new();
        for _ in 0..3_000 {
            chance.fill(&mut noise);
            drawn.insert(draw(&scores, &noise));
        }
        let worst = 512 - BEST_CHOICES / 2;
        assert!(
            drawn.iter().all(|choice| choice % 512 >= worst),
            "{drawn:?}"
        );
        assert_eq!(drawn.len(), BEST_CHOICES);
    }

    #[test]
    fn a_much_better_choice_wins_against_usual_luck() {
        let mut scores = [0.0; CHOICES];
        scores[700] = 90.0;
        assert_eq!(draw(&scores, &[1.0; CHOICES]), 700);
    }
}
