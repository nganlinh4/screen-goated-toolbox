use crate::engine::Engine;
use anyhow::{Context, Result};
use image::RgbImage;
use sgt_screen_text_detector_protocol::{recognition::Completion, stream::Region};
use std::{
    collections::HashSet,
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

mod budget;
mod catalog;
mod choice;
mod decoder;
mod dictionary;
mod direction;
mod dispatch;
mod gaps;
mod icons;
mod lines;
mod metadata;
mod pipeline;
mod plan;
mod reader;
mod router;
mod router_preprocess;
mod slot;

pub(crate) struct Recognizer {
    icons: icons::Icons,
    routers: Vec<router::Router>,
    readers: Vec<slot::Slot>,
    /// Readers may load while another one reads. On a graphics card the capture would
    /// have to wait for a load that has started.
    load_ahead: bool,
}

/// Longest wait for a second look at boxes that seem drawn. Even slow processors need
/// far less for them.
const ICON_READING_TIME: Duration = Duration::from_secs(10);

/// Script classifiers run one thread each, so more of them read more lines at once.
fn classifier_count(logical_cores: usize) -> usize {
    (logical_cores / 2).clamp(2, 6)
}

impl Recognizer {
    pub(crate) fn load(engine: &Engine, path: &Path) -> Result<Self> {
        let catalog = catalog::Catalog::read(path)?;
        let root = path.parent().context("missing reader package root")?;
        let icons = icons::Icons::load(engine, root, &catalog.icons)?;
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
            icons,
            routers,
            readers,
            load_ahead: engine.is_processor(),
        })
    }

    /// The regions that hold text, without the icons among them.
    pub(crate) fn without_icons(
        &mut self,
        capture_id: u64,
        image: &RgbImage,
        mut regions: Vec<Region>,
        cancel: &AtomicBool,
    ) -> Result<Vec<Region>> {
        let started = Instant::now();
        let icons::Drawn { icons, doubtful } = self.icons.find(image, &regions)?;
        let mut icons = icons.iter().map(|&i| regions[i].id).collect::<HashSet<_>>();
        if !doubtful.is_empty() {
            let boxes = doubtful.iter().map(|&i| regions[i].clone());
            let boxes = boxes.collect::<Vec<_>>();
            let crops = boxes
                .iter()
                .map(|region| crate::localization::crop(image, region, &regions))
                .collect::<Result<Vec<_>>>()?;
            let work = reader::Work {
                capture_id,
                crops: &crops.iter().collect::<Vec<_>>(),
                regions: &boxes,
                cancel,
                until: started + ICON_READING_TIME,
            };
            self.readers[0].reader()?.recognize(&work, |answer| {
                if !icons::is_text(&answer.seen) {
                    icons.insert(answer.completion.region_id);
                }
                Ok(())
            })?;
        }
        regions.retain(|region| !icons.contains(&region.id));
        eprintln!(
            "[DetectorPerf] capture={capture_id} icon_ms={:.1} icons={} doubtful={}",
            started.elapsed().as_secs_f64() * 1000.0,
            icons.len(),
            doubtful.len()
        );
        Ok(regions)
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
