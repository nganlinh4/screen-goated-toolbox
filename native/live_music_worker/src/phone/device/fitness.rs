//! Finds out in a second whether this phone can play, before the models are downloaded.

use super::{
    stage::{Stage, team},
    thread_id,
};
use crate::phone::{
    composer,
    layers::Hands,
    matrix::{Matrix, OUTPUTS},
};
use anyhow::{Result, ensure};
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// The shape of the largest tables of the composer.
const INPUTS: usize = composer::SIZE;
const WIDE: usize = 4 * INPUTS;
/// As many as no cache holds.
const TABLES: usize = 6;
/// The cores need this long to reach their usual clock.
const WARM_UP: Duration = Duration::from_millis(400);
const MEASURED: Duration = Duration::from_millis(100);
/// The fastest one counts, so that a busy moment does not rule out a good phone.
const ATTEMPTS: usize = 4;
/// All weights that the processor reads for one block.
const WEIGHTS: f32 = 1.46e9;
/// A block lasts 160 milliseconds, and composing one takes longer than reading its weights:
/// a Pixel 9 reads for 54 and composes for 74, or up to 112 beside the ink.
const LIMIT_MS: f32 = 75.0;

/// Fails with the reason if this phone cannot play.
pub(super) fn check(folder: &Path) -> Result<()> {
    let stage = Stage::at(folder)?;
    let block_ms = measure(&stage)?;
    super::log(&format!(
        "a block would take {block_ms:.0} ms, {}",
        stage.describe()
    ));
    ensure!(
        block_ms <= LIMIT_MS,
        "this phone's processor is too slow: {block_ms:.0} ms a block instead of {LIMIT_MS}"
    );
    Ok(())
}

fn measure(stage: &Stage) -> Result<f32> {
    let (team, mut pace) = team(stage.composing_cores(), composer::CORES)?;
    let mut hands = Hands::new(team);
    pace.settle();
    let seed = thread_id();
    let tables: Vec<Matrix> = (0..TABLES)
        .map(|_| Matrix::made_up(INPUTS, WIDE, seed))
        .collect();
    let values = [0.5; INPUTS];
    let mut out = vec![0.0; WIDE];
    let mut read_for = |time: Duration| {
        let (started, mut read) = (Instant::now(), 0);
        while started.elapsed() < time {
            for table in &tables {
                hands.multiply(table, &values, &mut out);
                read += INPUTS * WIDE;
            }
        }
        read as f32 / (started.elapsed().as_secs_f32() * 1_000.0)
    };
    read_for(WARM_UP);
    let fastest = (0..ATTEMPTS)
        .map(|_| read_for(MEASURED))
        .fold(0.0, f32::max);
    Ok(WEIGHTS / fastest)
}

const _: () = assert!(WIDE.is_multiple_of(OUTPUTS));

#[cfg(test)]
mod tests {
    use crate::phone::test_models;

    #[test]
    #[ignore = "needs a phone that can play"]
    fn a_phone_that_can_play_fits() {
        let models = test_models();
        let pack = models.parent().unwrap().parent().unwrap();
        let started = std::time::Instant::now();
        for _ in 0..3 {
            super::check(pack).unwrap();
        }
        println!("{} ms a check", started.elapsed().as_millis() / 3);
    }
}
