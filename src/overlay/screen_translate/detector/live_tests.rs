//! The reader as it is delivered: downloaded, installed, started and reading. Set
//! `SGT_READER_IMAGE` to a screenshot, and `SGT_READER_PROCESSOR` to leave a graphics
//! card alone.

use super::super::super::image_payload::prepare_png;
use super::detect;
use crate::component_registry::local_asr::Runtime;
use anyhow::{Context as _, Result};
use sgt_screen_text_detector_protocol::{recognition::Reading, stream::Event};
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Instant;

#[test]
#[ignore = "downloads the reader and reads the screenshot in SGT_READER_IMAGE"]
fn reads_a_screenshot_with_the_delivered_components() -> Result<()> {
    let path = std::env::var_os("SGT_READER_IMAGE").context("SGT_READER_IMAGE")?;
    let screenshot = crate::image_decode::load_from_memory(&std::fs::read(path)?)?.into_rgba8();
    if std::env::var_os("SGT_READER_PROCESSOR").is_some() {
        Runtime::give_up_on_graphics();
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let screen = prepare_png(&screenshot, &cancelled)?;
    for attempt in ["first use", "again"] {
        let started = Instant::now();
        let (mut regions, mut read) = (0, 0);
        detect(
            &screen.bytes,
            screen.width,
            screen.height,
            &cancelled,
            |event| {
                match event {
                    Event::Geometry { regions: found, .. } => regions = found.len(),
                    Event::Reading { completion } => {
                        read += usize::from(matches!(completion.reading, Reading::Text(_)));
                    }
                    _ => {}
                }
                Ok(())
            },
        )?;
        eprintln!(
            "{attempt}: {read} of {regions} lines read by {} in {:.1} s",
            Runtime::for_this_pc().id(),
            started.elapsed().as_secs_f64()
        );
        assert!(regions > 0 && read * 10 >= regions * 9);
    }
    super::shutdown_for_exit();
    Ok(())
}
