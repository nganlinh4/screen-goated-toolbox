//! Finds the 12 names of a style. Each is the closest one to what the names before it
//! leave over.

use super::{Hands, Tables};
use crate::{
    phone::{math, matrix::Matrix},
    score::{CHOICES, Style, TOKENS},
    style::MEANING,
};
use anyhow::Result;

pub(super) struct Namer {
    /// The square of the distance to each name, without the part that is the same for all:
    /// the weights are the names times -2.
    distances: Vec<Matrix>,
}

impl Namer {
    pub(super) fn load(tables: &Tables) -> Result<Self> {
        let distance = |level| tables.matrix(&format!("namer.{level}"), MEANING, CHOICES);
        Ok(Self {
            distances: (0..TOKENS).map(distance).collect::<Result<_>>()?,
        })
    }

    pub(super) fn name(&self, hands: &mut Hands, sound: &[f32]) -> Style {
        let mut rest = sound.to_vec();
        let mut distances = [0.0; CHOICES];
        let mut style = [0; TOKENS];
        for (token, table) in style.iter_mut().zip(&self.distances) {
            hands.multiply(table, &rest, &mut distances);
            let closest = (0..CHOICES)
                .min_by(|&a, &b| distances[a].total_cmp(&distances[b]))
                .unwrap_or_default();
            math::add_scaled(&mut rest, &table.weights_of(closest), 0.5);
            *token = closest as i64;
        }
        style
    }
}
