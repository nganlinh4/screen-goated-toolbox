//! Runs a preset without windows, clipboard, speech or history.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use serde::Serialize;
use windows::Win32::Foundation::RECT;

use crate::config::{Config, Preset};
use crate::overlay::process::chain::observer::{Attempt, ChainObserver, observe};
use crate::overlay::process::chain::{
    AutoPasteDestination, ChainStepRequest, ExecuteBlockRequest, next_block_indices, run_chain_step,
};
use crate::overlay::result::{ChainCancelToken, RefineContext};

pub(super) enum Input {
    Image(Vec<u8>),
    Audio(Vec<u8>),
    Text(String),
}

/// What one step was given and what it made of it.
#[derive(Debug, Serialize)]
pub(super) struct StepRun {
    pub step: usize,
    pub kind: String,
    pub context: &'static str,
    pub prompt: String,
    pub input: String,
    pub attempts: Vec<Attempt>,
    pub output: Option<String>,
    pub seconds: f64,
}

/// Answers in place of the models.
pub(super) type FakeAnswer = fn(&ExecuteBlockRequest<'_>) -> String;

struct Recorder {
    entered: Mutex<HashMap<usize, Instant>>,
    finished: mpsc::Sender<StepRun>,
    fake: Option<FakeAnswer>,
}

impl ChainObserver for Recorder {
    fn entered(&self, step: usize, _destination: AutoPasteDestination) {
        self.entered.lock().unwrap().insert(step, Instant::now());
    }

    fn answer(&self, request: &ExecuteBlockRequest<'_>) -> Option<String> {
        self.fake
            .filter(|_| request.block.block_type != "input_adapter")
            .map(|fake| fake(request))
    }

    fn finished(
        &self,
        request: &ExecuteBlockRequest<'_>,
        attempts: Vec<Attempt>,
        output: Option<&str>,
    ) {
        let entered = self.entered.lock().unwrap()[&request.block_idx];
        let _ = self.finished.send(StepRun {
            step: request.block_idx,
            kind: request.block.block_type.clone(),
            context: match request.context {
                RefineContext::None => "none",
                RefineContext::Image(_) => "image",
                RefineContext::Audio(_) => "audio",
            },
            prompt: request.final_prompt.to_string(),
            input: request.input_text.to_string(),
            attempts,
            output: output.map(str::to_string),
            seconds: entered.elapsed().as_secs_f64(),
        });
    }
}

/// Runs every step that the input reaches, in the order of their numbers.
pub(super) fn run(
    preset: &Preset,
    input: Input,
    config: Config,
    fake: Option<FakeAnswer>,
    time_limit: Duration,
) -> anyhow::Result<Vec<StepRun>> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let chain_id = format!("headless-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let (finished, runs) = mpsc::channel();
    let _observation = observe(
        &chain_id,
        Arc::new(Recorder {
            entered: Mutex::default(),
            finished,
            fake,
        }),
    );
    let mut blocks = preset.blocks.clone();
    for block in &mut blocks {
        block.show_overlay = false;
        block.auto_copy = false;
        block.auto_speak = false;
    }
    let (input_text, context) = match input {
        Input::Image(image) => (String::new(), RefineContext::Image(image.into())),
        Input::Audio(wav) => (String::new(), RefineContext::Audio(wav.into())),
        Input::Text(text) => (text, RefineContext::None),
    };
    let next_steps = |step| {
        next_block_indices(
            step,
            preset.blocks.len(),
            &preset.block_connections,
            preset.graph_explicit,
        )
    };
    let request = ChainStepRequest {
        block_idx: 0,
        input_text,
        current_rect: RECT::default(),
        reserved_rect: None,
        blocks,
        connections: preset.block_connections.clone(),
        graph_explicit: preset.graph_explicit,
        config,
        parent_hwnd: Arc::new(Mutex::new(None)),
        context,
        skip_execution: false,
        preprocessed_audio: None,
        visited_blocks: Vec::new(),
        processing_indicator_hwnd: None,
        cancel_token: ChainCancelToken::new(),
        preset_id: preset.id.clone(),
        disable_auto_paste: true,
        auto_paste_destination: AutoPasteDestination::External(None),
        chain_id,
        input_hwnd_refocus: None,
    };
    crate::bg_thread::spawn(move || run_chain_step(request));

    let deadline = Instant::now() + time_limit;
    let mut done: Vec<StepRun> = Vec::new();
    let mut expected = 1;
    while done.len() < expected {
        let left = deadline.saturating_duration_since(Instant::now());
        let run = runs
            .recv_timeout(left)
            .with_context(|| format!("{}: {} of {expected} steps ended", preset.id, done.len()))?;
        let output = run.output.as_deref().unwrap_or_default();
        if run.kind == "input_adapter" || !output.trim().is_empty() {
            expected += next_steps(run.step).len();
        }
        done.push(run);
    }
    done.sort_by_key(|run| run.step);
    Ok(done)
}
