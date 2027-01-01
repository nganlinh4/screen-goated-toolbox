//! Tables that are looked up by row: the numbers of a sound token, a wish or a word piece.

use super::tables::Tables;
use anyhow::{Context, Result};

pub(super) struct Rows {
    steps: &'static [u8],
    scale: &'static [f32],
    zero: &'static [f32],
    size: usize,
}

impl Rows {
    pub(super) fn load(tables: &Tables, name: &str, size: usize) -> Result<Self> {
        let scale: &[f32] = tables.get(&format!("{name}.scale"))?;
        Ok(Self {
            steps: tables.sized(name, scale.len() * size)?,
            zero: tables.sized(&format!("{name}.zero"), scale.len())?,
            scale,
            size,
        })
    }

    /// Adds a row, times `factor`, to `to`.
    pub(super) fn add(&self, row: usize, factor: f32, to: &mut [f32]) -> Result<()> {
        let steps = self.steps.get(row * self.size..).unwrap_or_default();
        let steps = steps
            .get(..self.size)
            .with_context(|| format!("the music model has no row {row}"))?;
        let (scale, zero) = (self.scale[row] * factor, self.zero[row]);
        for (to, &step) in to.iter_mut().zip(steps) {
            *to += (f32::from(step) - zero) * scale;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tables::tests::file, *};

    #[test]
    fn a_row_is_scaled_from_its_own_zero() {
        let (scale, zero) = ([0.5_f32, 2.0], [1.0_f32, 3.0]);
        let tables = file(&[
            ("r.scale", bytemuck::cast_slice(&scale)),
            ("r.zero", bytemuck::cast_slice(&zero)),
            ("r", &[1, 3, 5, 2]),
        ]);
        let rows = Rows::load(&tables, "r", 2).unwrap();
        let mut sum = [10.0, 10.0];
        rows.add(0, 1.0, &mut sum).unwrap();
        rows.add(1, 0.5, &mut sum).unwrap();
        assert_eq!(sum, [12.0, 10.0]);
        assert!(rows.add(2, 1.0, &mut sum).is_err());
    }
}
