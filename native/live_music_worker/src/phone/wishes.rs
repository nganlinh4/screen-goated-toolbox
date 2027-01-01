//! Turns a style and the wish for drums into what the composer looks at.

use super::{layers::Hands, math::LayerNorm, matrix::Matrix, rows::Rows, tables::Tables};
use crate::score::{self, Style, TOKENS, WISHES};
use anyhow::Result;

pub(super) const SIZE: usize = 256;
/// The names of a style are longer than those of the other wishes.
const STYLE_SIZE: usize = 768;

pub(super) struct Wishes {
    style: Rows,
    rest: Rows,
    /// Where the rows of each wish begin.
    places: [&'static [i32]; 2],
    adapt: Matrix,
    norm: LayerNorm,
}

impl Wishes {
    pub(super) fn load(tables: &Tables) -> Result<Self> {
        Ok(Self {
            style: Rows::load(tables, "wishes.style", STYLE_SIZE)?,
            rest: Rows::load(tables, "wishes.rest", SIZE)?,
            places: [
                tables.sized("wishes.style.places", TOKENS)?,
                tables.sized("wishes.rest.places", WISHES - TOKENS)?,
            ],
            adapt: tables.matrix("wishes.adapt", STYLE_SIZE, SIZE)?,
            norm: LayerNorm {
                scale: tables.sized("wishes.scale", SIZE)?,
                bias: tables.sized("wishes.bias", SIZE)?,
            },
        })
    }

    pub(super) fn understand(
        &self,
        hands: &mut Hands,
        style: &Style,
        drums: bool,
    ) -> Result<[f32; SIZE]> {
        let wishes = score::wishes(style, drums);
        let (names, rest) = wishes.split_at(TOKENS);
        let [name_places, rest_places] = self.places;
        let mut long = [0.0; STYLE_SIZE];
        for (wish, place) in names.iter().zip(name_places) {
            self.style
                .add(usize::try_from(wish + i64::from(*place))?, 1.0, &mut long)?;
        }
        // The model takes the mean of both parts, and of all wishes within the second.
        let mut sum = [0.0; SIZE];
        hands.multiply(&self.adapt, &long, &mut sum);
        for value in &mut sum {
            *value *= 0.5;
        }
        let share = 0.5 / rest.len() as f32;
        for (wish, place) in rest.iter().zip(rest_places) {
            self.rest
                .add(usize::try_from(wish + i64::from(*place))?, share, &mut sum)?;
        }
        let mut wish = [0.0; SIZE];
        self.norm.apply(&sum, &mut wish);
        Ok(wish)
    }
}
