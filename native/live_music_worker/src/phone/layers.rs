//! The parts that composer and sampler are made of.

use super::{
    math,
    matrix::{Input, Matrix, OUTPUTS},
    memory::Memory,
    tables::Tables,
    team::Team,
};
use anyhow::Result;

/// The numbers of one head, in both models.
pub(super) const WIDTH: usize = 128;
/// A feed-forward step is so much wider than what goes in.
const WIDENING: usize = 4;
/// About this many weights make one piece of work.
const PIECE: usize = 65_536;

/// Whoever multiplies: some cores and their current input.
pub(super) struct Hands {
    team: Team,
    input: Input,
}

impl Hands {
    pub(super) fn new(team: Team) -> Self {
        Self {
            team,
            input: Input::new(),
        }
    }

    pub(super) fn multiply(&mut self, matrix: &Matrix, values: &[f32], out: &mut [f32]) {
        self.multiply_and(matrix, values, out, |sum| sum);
    }

    /// Puts every output through `curve` as well.
    pub(super) fn multiply_and(
        &mut self,
        matrix: &Matrix,
        values: &[f32],
        out: &mut [f32],
        curve: impl Fn(f32) -> f32 + Sync,
    ) {
        debug_assert!(values.len() == matrix.inputs() && out.len() == matrix.outputs());
        self.input.set(values);
        let groups = (PIECE / (OUTPUTS * matrix.inputs())).max(1);
        let input = &self.input;
        self.team.share_out(out, groups * OUTPUTS, |piece, out| {
            let (chunks, _) = out.as_chunks_mut::<OUTPUTS>();
            for (group, out) in chunks.iter_mut().enumerate() {
                *out = matrix.multiply(piece * groups + group, input).map(&curve);
            }
        });
    }
}

/// A step in front of a question and one behind its answer.
pub(super) struct Scales {
    pub before: &'static [f32],
    pub after: &'static [f32],
}

impl Scales {
    pub(super) fn load(tables: &Tables, name: &str, size: usize) -> Result<Self> {
        Ok(Self {
            before: tables.sized(&format!("{name}.before"), size)?,
            after: tables.sized(&format!("{name}.after"), size)?,
        })
    }
}

/// Looks back at what the model noted before.
pub(super) struct Look {
    ask: Matrix,
    join: Matrix,
    scales: Scales,
    memory: Memory,
}

impl Look {
    pub(super) fn load(
        tables: &Tables,
        name: &str,
        size: usize,
        heads: usize,
        places: usize,
    ) -> Result<Self> {
        let asked = heads * WIDTH;
        Ok(Self {
            ask: tables.matrix(&format!("{name}.ask"), size, 3 * asked)?,
            join: tables.matrix(&format!("{name}.join"), asked, size)?,
            scales: Scales::load(tables, name, size)?,
            memory: Memory::new(heads, WIDTH, places),
        })
    }

    pub(super) fn keep(&mut self, place: usize, key: &[f32], value: &[f32]) {
        self.memory.keep(place, key, value);
    }

    /// Notes `state` at `place`, and adds to it what the first `filled` places know.
    pub(super) fn apply(
        &mut self,
        hands: &mut Hands,
        state: &mut [f32],
        place: usize,
        filled: usize,
    ) {
        let mut even = vec![0.0; state.len()];
        math::norm(state, self.scales.before, &mut even);
        let mut asked = vec![0.0; self.ask.outputs()];
        hands.multiply(&self.ask, &even, &mut asked);
        let (question, noted) = asked.split_at(self.join.inputs());
        let (key, value) = noted.split_at(question.len());
        self.memory.keep(place, key, value);
        let mut answer = vec![0.0; question.len()];
        self.memory
            .ask(question, filled, |score| score, &mut answer);
        hands.multiply(&self.join, &answer, &mut even);
        math::add_norm(state, &even, self.scales.after);
    }
}

/// Thinks about each step alone.
pub(super) struct Feed {
    widen: Matrix,
    narrow: Matrix,
    scales: Scales,
}

impl Feed {
    pub(super) fn load(tables: &Tables, name: &str, size: usize) -> Result<Self> {
        let wide = WIDENING * size;
        Ok(Self {
            widen: tables.matrix(&format!("{name}.widen"), size, wide)?,
            narrow: tables.matrix(&format!("{name}.narrow"), wide, size)?,
            scales: Scales::load(tables, name, size)?,
        })
    }

    pub(super) fn apply(&self, hands: &mut Hands, state: &mut [f32]) {
        let mut even = vec![0.0; state.len()];
        math::norm(state, self.scales.before, &mut even);
        let mut wide = vec![0.0; self.widen.outputs()];
        hands.multiply_and(&self.widen, &even, &mut wide, math::gelu);
        hands.multiply(&self.narrow, &wide, &mut even);
        math::add_norm(state, &even, self.scales.after);
    }
}
