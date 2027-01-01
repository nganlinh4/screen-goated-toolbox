//! Reads a text: what its words mean together, as 768 numbers.

use super::{Hands, Tables};
use crate::{
    phone::{
        math::{self, LayerNorm},
        matrix::Matrix,
        memory::Memory,
        rows::Rows,
    },
    style::MEANING,
    words::LENGTH,
};
use anyhow::Result;

const LAYERS: usize = 12;
const HEADS: usize = 12;
const WIDTH: usize = MEANING / HEADS;
const WIDE: usize = 4 * MEANING;
/// The step that sums the text up has larger heads.
const LAST_WIDTH: usize = WIDE / HEADS;
/// No score is larger than this.
const LIMIT: f32 = 50.0;

struct Layer {
    look_norm: LayerNorm,
    ask: Matrix,
    join: Matrix,
    feed_norm: LayerNorm,
    widen: Matrix,
    narrow: Matrix,
}

pub(super) struct Reader {
    pieces: Rows,
    /// Where in the text a piece stands.
    places: &'static [f32],
    layers: Vec<Layer>,
    end: End,
}

/// Sums up all pieces.
struct End {
    before: LayerNorm,
    question: &'static [f32],
    ask: Matrix,
    join: Matrix,
    after: LayerNorm,
}

fn norm(tables: &Tables, name: &str) -> Result<LayerNorm> {
    Ok(LayerNorm {
        scale: tables.sized(&format!("{name}.scale"), MEANING)?,
        bias: tables.sized(&format!("{name}.bias"), MEANING)?,
    })
}

impl Reader {
    pub(super) fn load(tables: &Tables) -> Result<Self> {
        let layer = |layer| {
            let name = |part| format!("text.{layer}.{part}");
            Ok(Layer {
                look_norm: norm(tables, &name("look"))?,
                ask: tables.matrix(&name("ask"), MEANING, 3 * MEANING)?,
                join: tables.matrix(&name("join"), MEANING, MEANING)?,
                feed_norm: norm(tables, &name("feed"))?,
                widen: tables.matrix(&name("widen"), MEANING, WIDE)?,
                narrow: tables.matrix(&name("narrow"), WIDE, MEANING)?,
            })
        };
        Ok(Self {
            pieces: Rows::load(tables, "text.pieces", MEANING)?,
            places: tables.sized("text.places", LENGTH * MEANING)?,
            layers: (0..LAYERS).map(layer).collect::<Result<_>>()?,
            end: End {
                before: norm(tables, "text.end")?,
                question: tables.sized("text.end.query", WIDE)?,
                ask: tables.matrix("text.end.ask", MEANING, 2 * WIDE)?,
                join: tables.matrix("text.end.join", WIDE, MEANING)?,
                after: norm(tables, "text.out")?,
            },
        })
    }

    pub(super) fn read(&self, hands: &mut Hands, pieces: &[i32]) -> Result<Vec<f32>> {
        let mut text = self.places[..pieces.len() * MEANING].to_vec();
        for (&piece, state) in pieces.iter().zip(text.as_chunks_mut::<MEANING>().0) {
            self.pieces.add(usize::try_from(piece)?, 1.0, state)?;
        }
        for layer in &self.layers {
            layer.look(hands, &mut text);
            for state in text.as_chunks_mut::<MEANING>().0 {
                layer.think(hands, state);
            }
        }
        Ok(self.end.sum_up(hands, &text))
    }
}

impl Layer {
    /// Every piece looks at all pieces.
    fn look(&self, hands: &mut Hands, text: &mut [f32]) {
        let pieces = text.len() / MEANING;
        let mut memory = Memory::new(HEADS, WIDTH, pieces);
        let mut questions = vec![0.0; text.len()];
        let (mut even, mut asked) = ([0.0; MEANING], [0.0; 3 * MEANING]);
        for (piece, state) in text.as_chunks::<MEANING>().0.iter().enumerate() {
            self.look_norm.apply(state, &mut even);
            hands.multiply(&self.ask, &even, &mut asked);
            let (question, noted) = asked.split_at(MEANING);
            questions[piece * MEANING..][..MEANING].copy_from_slice(question);
            let (key, value) = noted.split_at(MEANING);
            memory.keep(piece, key, value);
        }
        let limit = |score| math::soft_limit(score, LIMIT);
        let (mut answer, mut joined) = ([0.0; MEANING], [0.0; MEANING]);
        for (question, state) in questions.chunks(MEANING).zip(text.chunks_mut(MEANING)) {
            memory.ask(question, pieces, limit, &mut answer);
            hands.multiply(&self.join, &answer, &mut joined);
            math::add_scaled(state, &joined, 1.0);
        }
    }

    fn think(&self, hands: &mut Hands, state: &mut [f32]) {
        let (mut even, mut wide) = ([0.0; MEANING], [0.0; WIDE]);
        self.feed_norm.apply(state, &mut even);
        hands.multiply_and(&self.widen, &even, &mut wide, math::exact_gelu);
        hands.multiply(&self.narrow, &wide, &mut even);
        math::add_scaled(state, &even, 1.0);
    }
}

impl End {
    fn sum_up(&self, hands: &mut Hands, text: &[f32]) -> Vec<f32> {
        let pieces = text.len() / MEANING;
        let mut memory = Memory::new(HEADS, LAST_WIDTH, pieces);
        let (mut even, mut noted) = ([0.0; MEANING], [0.0; 2 * WIDE]);
        for (piece, state) in text.as_chunks::<MEANING>().0.iter().enumerate() {
            self.before.apply(state, &mut even);
            hands.multiply(&self.ask, &even, &mut noted);
            let (key, value) = noted.split_at(WIDE);
            memory.keep(piece, key, value);
        }
        let mut answer = [0.0; WIDE];
        memory.ask(self.question, pieces, |score| score, &mut answer);
        hands.multiply(&self.join, &answer, &mut even);
        let mut meaning = vec![0.0; MEANING];
        self.after.apply(&even, &mut meaning);
        meaning
    }
}
