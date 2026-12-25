//! Every built-in, step by step, with made-up answers.

use std::time::Duration;

use super::headless::{Input, StepRun, run};
use crate::config::preset::defaults::get_default_presets;
use crate::config::{Config, Preset};

const TYPED: &str = "what the user selected or typed";

/// The built-ins that do something with an input themselves.
fn working_presets() -> impl Iterator<Item = Preset> {
    get_default_presets()
        .into_iter()
        .filter(|preset| !preset.is_master)
}

fn run_with_made_up_answers(preset: &Preset) -> Vec<StepRun> {
    let input = match preset.preset_type.as_str() {
        "image" => Input::Image(vec![1]),
        "audio" => Input::Audio(vec![1]),
        _ => Input::Text(TYPED.to_string()),
    };
    run(
        preset,
        input,
        Config::default(),
        Some(|request| format!("answer of step {}", request.block_idx)),
        Duration::from_secs(20),
    )
    .unwrap()
}

/// The step that hands its result to this one.
fn previous_step(preset: &Preset, step: usize) -> Option<usize> {
    if preset.block_connections.is_empty() {
        return step.checked_sub(1);
    }
    preset
        .block_connections
        .iter()
        .find_map(|&(from, to)| (to == step).then_some(from))
}

#[test]
fn every_step_runs_once_on_the_result_of_the_step_before() {
    for preset in working_presets() {
        let runs = run_with_made_up_answers(&preset);
        let steps: Vec<_> = runs.iter().map(|run| run.step).collect();
        let all: Vec<_> = (0..preset.blocks.len()).collect();
        assert_eq!(steps, all, "{}", preset.id);

        for run in &runs {
            let previous = previous_step(&preset, run.step);
            let before = previous.map(|step| &runs[step]);
            let expected = match before {
                Some(before) => before.output.clone().unwrap(),
                None if preset.preset_type == "text" => TYPED.to_string(),
                None => String::new(),
            };
            assert_eq!(run.input, expected, "{} step {}", preset.id, run.step);
        }
    }
}

#[test]
fn a_model_gets_the_image_or_recording_it_works_on() {
    for preset in working_presets() {
        for run in run_with_made_up_answers(&preset) {
            let needed = match run.kind.as_str() {
                "image" => "image",
                "audio" => "audio",
                "text" => "none",
                _ => continue,
            };
            assert_eq!(run.context, needed, "{} step {}", preset.id, run.step);
        }
    }
}

#[test]
fn a_model_is_told_the_language_by_name() {
    for preset in working_presets() {
        for run in run_with_made_up_answers(&preset) {
            let place = format!("{} step {}", preset.id, run.step);
            assert!(!run.prompt.contains("{language"), "{place}: {}", run.prompt);
            let block = &preset.blocks[run.step];
            if block.prompt.contains("{language") {
                assert!(run.prompt.contains(&block.selected_language), "{place}");
            }
        }
    }
}

#[test]
fn a_preset_that_pastes_copies_its_last_result_and_nothing_else() {
    for preset in working_presets().filter(|preset| preset.auto_paste) {
        let copied: Vec<_> = (0..preset.blocks.len())
            .filter(|&step| preset.blocks[step].auto_copy)
            .collect();
        assert_eq!(copied, [preset.blocks.len() - 1], "{}", preset.id);
    }
}

#[test]
fn a_preset_ends_with_something_the_user_gets() {
    for preset in working_presets() {
        let last = (0..preset.blocks.len()).filter(|&step| {
            preset
                .block_connections
                .iter()
                .all(|&(from, _)| from != step)
                && (!preset.block_connections.is_empty() || step + 1 == preset.blocks.len())
        });
        for step in last {
            let block = &preset.blocks[step];
            assert!(
                block.show_overlay || block.auto_copy || block.auto_speak,
                "{} step {step}",
                preset.id
            );
        }
    }
}
