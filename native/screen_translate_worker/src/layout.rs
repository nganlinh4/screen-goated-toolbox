use crate::engine::{Engine, Input, Role, Runner};
use anyhow::{Result, bail};
use image::RgbImage;
use sgt_screen_text_detector_protocol::stream::{LayoutKind, LayoutRegion};
use std::path::Path;

pub(crate) struct Layout {
    model: Runner,
}

impl Layout {
    pub(crate) fn load(engine: &Engine, model: &Path) -> Result<Self> {
        let mut layout = Self {
            model: engine.open_one(model, Role::Layout)?,
        };
        layout.detect(&RgbImage::new(800, 800))?;
        Ok(layout)
    }

    /// Returns the memory of the last screen.
    pub(crate) fn put_away(&mut self) {
        self.model.put_away();
    }

    /// Gets ready for another screen.
    pub(crate) fn prepare(&mut self) -> Result<()> {
        self.model.prepare(&[
            ("image", &[1, 3, 800, 800]),
            ("im_shape", &[1, 2]),
            ("scale_factor", &[1, 2]),
        ])
    }

    pub(crate) fn detect(&mut self, image: &RgbImage) -> Result<Vec<LayoutRegion>> {
        let resized =
            image::imageops::resize(image, 800, 800, image::imageops::FilterType::CatmullRom);
        let mut values = vec![0.0_f32; 3 * 800 * 800];
        for (index, pixel) in resized.pixels().enumerate() {
            for channel in 0..3 {
                values[channel * 800 * 800 + index] = f32::from(pixel[channel]) / 255.0;
            }
        }
        let inputs = [
            Input {
                name: "image",
                shape: &[1, 3, 800, 800],
                values: &values,
            },
            Input {
                name: "im_shape",
                shape: &[1, 2],
                values: &[800.0, 800.0],
            },
            Input {
                name: "scale_factor",
                shape: &[1, 2],
                values: &[800.0 / image.height() as f32, 800.0 / image.width() as f32],
            },
        ];
        self.model.run(&inputs, |outputs| {
            let (shape, boxes) = outputs.scores(0)?;
            regions(&shape, boxes, image)
        })
    }
}

/// Keeps the confident areas, clipped to the image.
fn regions(shape: &[i64], boxes: &[f32], image: &RgbImage) -> Result<Vec<LayoutRegion>> {
    if shape.len() != 2 || shape[1] != 7 {
        bail!("unexpected advisory layout shape");
    }
    let mut result = Vec::new();
    for row in boxes.as_chunks::<7>().0 {
        if row.iter().any(|value| !value.is_finite()) || row[1] < 0.5 {
            continue;
        }
        let bounds = [
            row[2].clamp(0.0, image.width() as f32),
            row[3].clamp(0.0, image.height() as f32),
            row[4].clamp(0.0, image.width() as f32),
            row[5].clamp(0.0, image.height() as f32),
        ];
        if bounds[2] <= bounds[0] || bounds[3] <= bounds[1] {
            continue;
        }
        let kind = match row[0] as u32 {
            21 => LayoutKind::Table,
            23 => LayoutKind::VerticalText,
            0 | 2 | 4 | 6 | 7 | 8 | 10 | 12 | 17 | 18 | 19 | 22 | 24 => LayoutKind::Text,
            _ => LayoutKind::Other,
        };
        result.push(LayoutRegion { bounds, kind });
    }
    Ok(result)
}
