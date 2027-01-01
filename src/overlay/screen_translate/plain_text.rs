//! Reads the text of a picture on this PC, with the reader that Screen Translate
//! uses. An image step of a preset reaches it through the model catalog.

use std::sync::{Arc, atomic::AtomicBool};

use anyhow::{Context as _, Result};
use sgt_screen_text_detector_protocol::{
    recognition::Reading,
    stream::{Event, LayoutKind},
};

use super::source_bounds::SourceBounds;
use super::text_layout::{self, Piece};
use super::{detector, failure::Stage, image_payload};

/// The picture was read and holds no text: an outcome to tell the user plainly.
#[derive(Debug)]
pub(crate) struct NoTextFound;

impl std::fmt::Display for NoTextFound {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("no text was found in the picture")
    }
}

impl std::error::Error for NoTextFound {}

/// Starts the reader while the user is still selecting.
pub(crate) fn prepare_reader() {
    detector::prepare(Arc::new(AtomicBool::new(false)));
}

/// Downloads and starts the reader first when it is not ready yet; both show
/// their own progress.
pub(crate) fn read_text(image: &image::RgbaImage, cancelled: &Arc<AtomicBool>) -> Result<String> {
    let payload = image_payload::prepare_png(image, cancelled).context(Stage::Reading)?;
    let mut regions = Vec::new();
    let mut tables = Vec::new();
    let mut readings = Vec::new();
    detector::incremental::detect(
        &payload.bytes,
        payload.width,
        payload.height,
        cancelled,
        |mut event| {
            payload.map_event(&mut event);
            match event {
                Event::Geometry {
                    regions: found,
                    layout,
                    ..
                } => {
                    regions = found;
                    let known = layout.iter().filter(|it| it.kind == LayoutKind::Table);
                    tables = known.map(|table| table.bounds).collect();
                }
                Event::Reading { completion } => readings.push(completion),
                _ => {}
            }
            Ok(())
        },
    )?;
    let mut pieces = Vec::new();
    for completion in readings {
        let Reading::Text(text) = completion.reading else {
            continue;
        };
        let region = regions.iter().find(|it| it.id == completion.region_id);
        let quad = &region.context("unknown OCR region")?.quad;
        let bounds = SourceBounds::from_quad(quad, image.width(), image.height())?;
        pieces.push(Piece {
            region: bounds.pixels(),
            text,
        });
    }
    let text = text_layout::plain_text(&pieces, &tables);
    anyhow::ensure!(!text.is_empty(), NoTextFound);
    Ok(text)
}

#[cfg(test)]
#[path = "plain_text_tests.rs"]
mod tests;
