//! Compares the composer with the original model over music whose style and drums change.

use super::*;
use crate::{
    phone::{math, tables::Reading, test_models},
    score::{CHOICES, TEMPERATURE},
};

/// A start, whether there are drums, and a style.
const PART: usize = 2 + TOKENS;

/// How much of the original's chances the same choices get here, and whether the most
/// likely choice is the same.
fn compare(scores: &[f32], original: &[f32]) -> (f32, bool) {
    let shares = |scores: &[f32]| {
        let mut shares: Vec<f32> = scores.iter().map(|score| score / TEMPERATURE).collect();
        math::softmax(&mut shares);
        shares
    };
    let (own, original) = (shares(scores), shares(original));
    let common = own.iter().zip(&original).map(|(a, b)| a.min(*b)).sum();
    let best = |shares: &[f32]| (0..CHOICES).max_by(|&a, &b| shares[a].total_cmp(&shares[b]));
    (common, best(&own) == best(&original))
}

#[test]
#[ignore = "needs the models of the phone"]
fn scores_follow_the_original_through_every_change() {
    let folder = test_models();
    let open = |name| Tables::open(&folder.join(name), Reading::Now).unwrap();
    let (models, reference) = (
        open("music.safetensors"),
        open("reference-music.safetensors"),
    );
    let mut composer = Composer::load(&models, Team::new(1, |_| ()).unwrap()).unwrap();
    let tokens: &[i32] = reference.get("tokens").unwrap();
    let scores: &[f32] = reference.get("scores").unwrap();
    let program: &[i32] = reference.get("program").unwrap();
    let mut parts = program.as_chunks::<PART>().0.iter().peekable();
    let (mut common, mut same, mut levels) = (0.0, 0, 0);
    let report = |common: &mut f32, same: &mut i32, levels: &mut i32, step: usize| {
        let count = *levels as f32;
        let (shared, best) = (*common / count, *same as f32 / count);
        println!("until step {step}: {shared:.4} of the chances, {best:.4} same best choice");
        assert!(shared > 0.97 && best > 0.95);
        (*common, *same, *levels) = (0.0, 0, 0);
    };
    composer.start_over();
    for (step, played) in tokens.as_chunks::<TOKENS>().0.iter().enumerate() {
        if let Some(part) = parts.next_if(|part| part[0] as usize == step) {
            if step > 0 {
                report(&mut common, &mut same, &mut levels, step);
            }
            let style = std::array::from_fn(|index| part[2 + index].into());
            composer.follow(&style, part[1] != 0).unwrap();
        }
        let mut last = composer.listen().unwrap();
        for (level, &token) in played.iter().enumerate() {
            let own = composer.sampler.score(&mut composer.hands, level, &last);
            let original = &scores[(step * TOKENS + level) * CHOICES..][..CHOICES];
            let (chances, best) = compare(&own, original);
            common += chances;
            same += i32::from(best);
            levels += 1;
            last.fill(0.0);
            composer.notes.add(token as usize, 1.0, &mut last).unwrap();
        }
        composer.previous = std::array::from_fn(|index| played[index].into());
    }
    report(&mut common, &mut same, &mut levels, tokens.len() / TOKENS);
}

#[test]
#[ignore = "needs the models of the phone"]
fn steps_take_little_time() {
    let models = Tables::open(&test_models().join("music.safetensors"), Reading::Now).unwrap();
    let mut composer = Composer::load(&models, Team::new(1, |_| ()).unwrap()).unwrap();
    let started = std::time::Instant::now();
    for _ in 0..40 {
        composer.step().unwrap();
    }
    println!(
        "{:.1} ms a step",
        started.elapsed().as_secs_f32() * 1_000.0 / 40.0
    );
}
