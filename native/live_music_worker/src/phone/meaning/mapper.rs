//! Finds the sound that belongs to a meaning.
//!
//! The model was made to change noise into a sound in many small steps and then taught to
//! do it in one, so it still takes a time, and its noise is always the same.

use super::{Hands, Tables};
use crate::{
    phone::{math, matrix::Matrix, memory::Memory},
    style::MEANING,
};
use anyhow::Result;

const LAYERS: usize = 8;
/// The sound is made as 12 parts of 256 numbers.
const PARTS: usize = 12;
const SIZE: usize = 256;
const WIDE: usize = 4 * SIZE;
const HEADS: usize = 8;
const WIDTH: usize = 64;
const ASKED: usize = HEADS * WIDTH;
const TIME: usize = 256;
/// No score is larger than this.
const LIMIT: f32 = 30.0;
/// One over the root of `WIDTH`.
const QUESTION_SCALE: f32 = 0.125;

/// Every part of a layer first bends its input by what the meaning says.
struct Bend {
    adapt: Matrix,
    scale: &'static [f32],
}

impl Bend {
    fn load(tables: &Tables, name: &str) -> Result<Self> {
        Ok(Self {
            adapt: tables.matrix(&format!("{name}.adapt"), TIME + MEANING, 2 * SIZE)?,
            scale: tables.sized(&format!("{name}.scale"), SIZE)?,
        })
    }

    /// The scale and the shift that belong to this meaning.
    fn for_meaning(&self, hands: &mut Hands, meaning: &[f32]) -> [f32; 2 * SIZE] {
        let mut bend = [0.0; 2 * SIZE];
        hands.multiply(&self.adapt, meaning, &mut bend);
        for (bend, scale) in bend[..SIZE].iter_mut().zip(self.scale) {
            *bend = (*bend + 1.0) * scale;
        }
        bend
    }
}

fn bent(state: &[f32], bend: &[f32; 2 * SIZE]) -> [f32; SIZE] {
    let even = math::even_out(state);
    std::array::from_fn(|index| state[index] * even * bend[index] + bend[SIZE + index])
}

struct Layer {
    look: Bend,
    ask: Matrix,
    join: Matrix,
    empty: [Vec<f32>; 2],
    feed: Bend,
    widen: Matrix,
    narrow: Matrix,
}

pub(super) struct Mapper {
    start: &'static [f32],
    time: &'static [f32],
    turns: Turns,
    layers: Vec<Layer>,
    end: Matrix,
}

impl Mapper {
    pub(super) fn load(tables: &Tables) -> Result<Self> {
        let layer = |layer| Layer::load(tables, &format!("mapper.{layer}"));
        Ok(Self {
            start: tables.sized("mapper.start", PARTS * SIZE)?,
            time: tables.sized("mapper.time", TIME)?,
            turns: Turns::new(tables.sized("mapper.turns", WIDTH / 2)?),
            layers: (0..LAYERS).map(layer).collect::<Result<_>>()?,
            end: tables.matrix("mapper.end", PARTS * SIZE, MEANING)?,
        })
    }

    pub(super) fn map(&self, hands: &mut Hands, meaning: &[f32]) -> Vec<f32> {
        let meaning = [self.time, meaning].concat();
        let mut sound = self.start.to_vec();
        for layer in &self.layers {
            layer.look(hands, &meaning, &self.turns, &mut sound);
            layer.think(hands, &meaning, &mut sound);
        }
        let mut style = vec![0.0; MEANING];
        hands.multiply(&self.end, &sound, &mut style);
        style
    }
}

impl Layer {
    fn load(tables: &Tables, name: &str) -> Result<Self> {
        let name = |part| format!("{name}.{part}");
        let empty_key: &[f32] = tables.sized(&name("empty_key"), ASKED)?;
        let empty_value: &[f32] = tables.sized(&name("empty_value"), ASKED)?;
        // Only the other scores carry the scale of the question.
        let empty_key = empty_key
            .iter()
            .map(|value| value / QUESTION_SCALE)
            .collect();
        Ok(Self {
            look: Bend::load(tables, &name("look"))?,
            ask: tables.matrix(&name("ask"), SIZE, 3 * ASKED)?,
            join: tables.matrix(&name("join"), ASKED, SIZE)?,
            empty: [empty_key, empty_value.to_vec()],
            feed: Bend::load(tables, &name("feed"))?,
            widen: tables.matrix(&name("widen"), SIZE, WIDE)?,
            narrow: tables.matrix(&name("narrow"), WIDE, SIZE)?,
        })
    }

    /// Every part looks at all parts and at one empty place.
    fn look(&self, hands: &mut Hands, meaning: &[f32], turns: &Turns, sound: &mut [f32]) {
        let bend = self.look.for_meaning(hands, meaning);
        let mut memory = Memory::new(HEADS, WIDTH, 1 + PARTS);
        memory.keep(0, &self.empty[0], &self.empty[1]);
        let mut asked = [[0.0; 3 * ASKED]; PARTS];
        for (part, asked) in asked.iter_mut().enumerate() {
            let state = bent(&sound[part * SIZE..][..SIZE], &bend);
            hands.multiply(&self.ask, &state, asked);
            let (question, noted) = asked.split_at_mut(ASKED);
            let (key, value) = noted.split_at_mut(ASKED);
            turns.turn(part, question);
            turns.turn(part, key);
            memory.keep(1 + part, key, value);
        }
        let limit = |score| math::soft_limit(score * QUESTION_SCALE, LIMIT);
        let (mut answer, mut joined) = ([0.0; ASKED], [0.0; SIZE]);
        for (asked, state) in asked.iter().zip(sound.as_chunks_mut::<SIZE>().0) {
            memory.ask(&asked[..ASKED], 1 + PARTS, limit, &mut answer);
            hands.multiply(&self.join, &answer, &mut joined);
            math::add_scaled(state, &joined, 1.0);
        }
    }

    fn think(&self, hands: &mut Hands, meaning: &[f32], sound: &mut [f32]) {
        let bend = self.feed.for_meaning(hands, meaning);
        let (mut wide, mut narrow) = ([0.0; WIDE], [0.0; SIZE]);
        for state in sound.as_chunks_mut::<SIZE>().0 {
            hands.multiply_and(&self.widen, &bent(state, &bend), &mut wide, math::gelu);
            hands.multiply(&self.narrow, &wide, &mut narrow);
            math::add_scaled(state, &narrow, 1.0);
        }
    }
}

/// Keys and questions are turned by their part's number, so that their product depends on
/// how far two parts lie from each other.
struct Turns(Vec<[[f32; WIDTH / 2]; 2]>);

impl Turns {
    fn new(speeds: &[f32]) -> Self {
        let turn = |part: usize| {
            let angle = |index: usize| part as f32 * speeds[index];
            [
                std::array::from_fn(|index| angle(index).cos()),
                std::array::from_fn(|index| angle(index).sin()),
            ]
        };
        Self((0..PARTS).map(turn).collect())
    }

    fn turn(&self, part: usize, heads: &mut [f32]) {
        let [cos, sin] = &self.0[part];
        for head in heads.as_chunks_mut::<WIDTH>().0 {
            let (low, high) = head.split_at_mut(WIDTH / 2);
            for index in 0..WIDTH / 2 {
                let (x, y) = (low[index], high[index]);
                low[index] = x * cos[index] - y * sin[index];
                high[index] = x * sin[index] + y * cos[index];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_product_depends_only_on_the_distance() {
        let speeds: Vec<f32> = (0..WIDTH / 2)
            .map(|index| 1.0 / (1 + index) as f32)
            .collect();
        let turns = Turns::new(&speeds);
        let product = |a: usize, b: usize| {
            let (mut question, mut key) = ([1.0; WIDTH], [0.5; WIDTH]);
            turns.turn(a, &mut question);
            turns.turn(b, &mut key);
            math::dot(&question, &key)
        };
        assert!((product(1, 4) - product(6, 9)).abs() < 1e-4);
        assert!((product(1, 4) - product(1, 5)).abs() > 1e-2);
    }
}
