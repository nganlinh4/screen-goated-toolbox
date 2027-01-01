//! The screen reader: PaddleOCR models and the worker that runs them.

use super::ai_worker::{AiWorker, DeliveredFile, Delivery, State};

mod protocol;
#[cfg(test)]
mod tests;

include!(concat!(
    env!("OUT_DIR"),
    "/screen_text_detector_delivery.rs"
));

pub(crate) static WORKER: AiWorker = AiWorker {
    id: "screen-text-detector",
    contract: "windows-screen-text-detector-v1",
    executable: "bin/x64/sgt-screen-text-detector-worker.exe",
    model_dir: "models/pp-ocr-screen-text",
    needs: &["models/pp-ocr-screen-text/readers.json"],
    compatible: protocol::validate,
    built_in: &BUILT_IN,
    state: State::new(),
};

pub(crate) fn remove() -> anyhow::Result<()> {
    crate::overlay::screen_translate::stop_detector();
    WORKER.remove()
}
