//! Where the text on a screen is, and how the screen is laid out.

use crate::{engine::Engine, layout::Layout, localization::Locator};
use anyhow::{Result, anyhow};
use image::RgbImage;
use sgt_screen_text_detector_protocol::stream::{LayoutRegion, Region};
use std::time::Instant;

pub(crate) struct Geometry {
    locator: Locator,
    layout: Layout,
    one_at_a_time: bool,
}

impl Geometry {
    pub(crate) fn new(engine: &Engine, locator: Locator, layout: Layout) -> Self {
        Self {
            locator,
            layout,
            one_at_a_time: engine.is_processor(),
        }
    }

    pub(crate) fn find(
        &mut self,
        capture: u64,
        image: &RgbImage,
    ) -> Result<(Vec<Region>, Vec<LayoutRegion>)> {
        let Self {
            locator, layout, ..
        } = self;
        if self.one_at_a_time {
            // Each model uses every core and gigabytes of memory, which reading needs next.
            let regions = timed(capture, "locator", || locator.locate(image));
            locator.put_away();
            let areas = timed(capture, "layout", || layout.detect(image));
            layout.put_away();
            return Ok((regions?, areas?));
        }
        std::thread::scope(|scope| {
            let areas = scope.spawn(|| timed(capture, "layout", || layout.detect(image)));
            let regions = timed(capture, "locator", || locator.locate(image))?;
            let areas = areas
                .join()
                .map_err(|_| anyhow!("layout thread failed"))??;
            Ok((regions, areas))
        })
    }

    /// Gets ready for another screen of the same size while nobody is waiting.
    pub(crate) fn prepare(&mut self) -> Result<()> {
        self.locator.prepare()?;
        self.layout.prepare()
    }
}

fn timed<T>(capture: u64, step: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let started = Instant::now();
    let result = work()?;
    eprintln!(
        "[DetectorPerf] capture={capture} {step}_ms={:.1}",
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(result)
}
