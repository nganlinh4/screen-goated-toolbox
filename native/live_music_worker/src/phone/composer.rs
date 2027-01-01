//! Writes the music: 12 sound tokens for every step of 40 milliseconds.

use super::{
    layers::{Feed, Hands, Look, Scales, WIDTH},
    math,
    matrix::Matrix,
    memory::Memory,
    rows::Rows,
    sampler::Sampler,
    tables::Tables,
    team::Team,
    wishes::{self, Wishes},
};
use crate::score::{Step, Style, TOKENS};
use anyhow::Result;

/// The composer uses as many cores. A third one helps little, because reading the weights
/// from memory takes the time.
pub(super) const CORES: usize = 2;
const LAYERS: usize = 12;
const HEADS: usize = 8;
/// The numbers that describe one moment.
pub(super) const SIZE: usize = HEADS * WIDTH;
/// A step sees itself and the 41 before it.
const REMEMBERED: usize = 42;
/// The first place stands for the time before the music and never changes.
const PLACES: usize = 1 + REMEMBERED;

struct Layer {
    look: Look,
    follow: Follow,
    feed: Feed,
}

/// Looks at the style of the last steps, because a new style takes over little by little.
struct Follow {
    ask: Matrix,
    join: Matrix,
    tell: Matrix,
    scales: Scales,
    memory: Memory,
    /// Key and value of the style that is wanted now.
    wanted: Vec<f32>,
}

impl Follow {
    fn load(tables: &Tables, name: &str) -> Result<Self> {
        let mut memory = Memory::new(HEADS, WIDTH, PLACES);
        let empty = |part| tables.sized(&format!("{name}.empty_{part}"), SIZE);
        memory.keep(0, empty("key")?, empty("value")?);
        Ok(Self {
            ask: tables.matrix(&format!("{name}.ask"), SIZE, SIZE)?,
            join: tables.matrix(&format!("{name}.join"), SIZE, SIZE)?,
            tell: tables.matrix(&format!("{name}.tell"), wishes::SIZE, 2 * SIZE)?,
            scales: Scales::load(tables, name, SIZE)?,
            memory,
            wanted: vec![0.0; 2 * SIZE],
        })
    }

    fn apply(&mut self, hands: &mut Hands, state: &mut [f32], place: usize, filled: usize) {
        let (key, value) = self.wanted.split_at(SIZE);
        self.memory.keep(place, key, value);
        let (mut even, mut question) = ([0.0; SIZE], [0.0; SIZE]);
        math::norm(state, self.scales.before, &mut even);
        hands.multiply(&self.ask, &even, &mut question);
        let mut answer = [0.0; SIZE];
        self.memory
            .ask(&question, filled, |score| score, &mut answer);
        hands.multiply(&self.join, &answer, &mut even);
        math::add_norm(state, &even, self.scales.after);
    }
}

pub(super) struct Composer {
    hands: Hands,
    notes: Rows,
    wishes: Wishes,
    layers: Vec<Layer>,
    sampler: Sampler,
    steps: usize,
    previous: Step,
}

impl Composer {
    pub(super) fn load(tables: &Tables, team: Team) -> Result<Self> {
        let layer = |layer| {
            let name = |part| format!("composer.{layer}.{part}");
            let mut look = Look::load(tables, &name("look"), SIZE, HEADS, PLACES)?;
            let empty = |part| tables.sized(&name(part), SIZE);
            look.keep(0, empty("look.empty_key")?, empty("look.empty_value")?);
            Ok(Layer {
                look,
                follow: Follow::load(tables, &name("style"))?,
                feed: Feed::load(tables, &name("feed"), SIZE)?,
            })
        };
        Ok(Self {
            hands: Hands::new(team),
            notes: Rows::load(tables, "notes", SIZE)?,
            wishes: Wishes::load(tables)?,
            layers: (0..LAYERS).map(layer).collect::<Result<_>>()?,
            sampler: Sampler::load(tables)?,
            steps: 0,
            previous: [0; TOKENS],
        })
    }

    /// Forgets the music so far.
    pub(super) fn start_over(&mut self) {
        self.steps = 0;
        self.previous = [0; TOKENS];
    }

    /// The music turns to this style from the next step on.
    pub(super) fn follow(&mut self, style: &Style, drums: bool) -> Result<()> {
        let wish = self.wishes.understand(&mut self.hands, style, drums)?;
        for Layer { follow, .. } in &mut self.layers {
            self.hands.multiply(&follow.tell, &wish, &mut follow.wanted);
        }
        Ok(())
    }

    pub(super) fn step(&mut self) -> Result<Step> {
        let state = self.listen()?;
        let tokens = self.sampler.choose(&mut self.hands, &self.notes, &state)?;
        self.previous = tokens;
        Ok(tokens)
    }

    /// What the model makes of the music so far.
    fn listen(&mut self) -> Result<[f32; SIZE]> {
        let mut state = [0.0; SIZE];
        for &token in &self.previous {
            self.notes
                .add(usize::try_from(token)?, 1.0 / TOKENS as f32, &mut state)?;
        }
        let place = 1 + self.steps % REMEMBERED;
        self.steps += 1;
        let filled = 1 + self.steps.min(REMEMBERED);
        for layer in &mut self.layers {
            layer.look.apply(&mut self.hands, &mut state, place, filled);
            layer
                .follow
                .apply(&mut self.hands, &mut state, place, filled);
            layer.feed.apply(&mut self.hands, &mut state);
        }
        Ok(state)
    }
}

#[cfg(test)]
mod reference_tests;
