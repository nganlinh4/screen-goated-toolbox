use crate::engine::Engine;
use anyhow::{Context, Result};
use image::RgbImage;
use sgt_screen_text_detector_protocol::{recognition::Completion, stream::Region};
use std::{path::Path, sync::atomic::AtomicBool};

mod budget;
mod catalog;
mod choice;
mod decoder;
mod dictionary;
mod dispatch;
mod lines;
mod metadata;
mod pipeline;
mod plan;
mod reader;
mod router;
mod router_preprocess;
mod slot;

pub(crate) struct Recognizer {
    routers: Vec<router::Router>,
    readers: Vec<slot::Slot>,
    /// Readers may load while another one reads. On a graphics card the capture would
    /// have to wait for a load that has started.
    load_ahead: bool,
}

/// Script classifiers run one thread each, so more of them read more lines at once.
fn classifier_count(logical_cores: usize) -> usize {
    (logical_cores / 2).clamp(2, 6)
}

impl Recognizer {
    pub(crate) fn load(engine: &Engine, path: &Path) -> Result<Self> {
        let catalog = catalog::Catalog::read(path)?;
        let root = path.parent().context("missing reader package root")?;
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let routers = router::Router::load(engine, root, &catalog, classifier_count(cores))?;
        // Every capture needs the first reader. The others wait for the first line in
        // their script: each holds hundreds of megabytes of graphics memory, most
        // screens need none of them, and a capture would wait behind their loading.
        let readers = catalog
            .readers
            .into_iter()
            .enumerate()
            .map(|(index, spec)| slot::Slot::open(engine, root, spec, index == 0))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            routers,
            readers,
            load_ahead: engine.is_processor(),
        })
    }

    pub(crate) fn recognize(
        &mut self,
        capture_id: u64,
        image: &RgbImage,
        regions: &[Region],
        cancel: &AtomicBool,
        mut emit: impl FnMut(&Completion) -> Result<()>,
    ) -> Result<()> {
        pipeline::recognize(
            &mut self.routers,
            &mut self.readers,
            pipeline::Capture {
                capture_id,
                image,
                regions,
                cancel,
                load_ahead: self.load_ahead,
            },
            &mut emit,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifiers_scale_with_the_processor_within_bounds() {
        assert_eq!([1, 4, 8, 12, 64].map(classifier_count), [2, 2, 4, 6, 6]);
    }
}
