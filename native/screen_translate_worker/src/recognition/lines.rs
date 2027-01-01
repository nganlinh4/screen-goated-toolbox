use anyhow::{Result, bail};
use image::{RgbImage, imageops::FilterType};
use std::ops::Range;

pub(super) const HEIGHT: usize = 48;
pub(super) const MAX_WIDTH: usize = 3200;
const MIN_WIDTH: usize = 320;
const CONTEXT: usize = 256;
/// Most lines in one batch.
pub(super) const BATCH: usize = 16;
/// Most padded width in one batch: sixteen lines of 640. Time and memory follow it, so
/// without a bound sixteen screen-wide lines kept integrated graphics silent for longer
/// than the host waits.
pub(super) const BATCH_WIDTH: usize = BATCH * 640;
/// Own widths are rounded up to this, so that some of them repeat.
const STEP: usize = 32;
const CORE: usize = MAX_WIDTH - 2 * CONTEXT;

pub(super) struct Tile {
    pub image: RgbImage,
    pub owned: Range<usize>,
    /// Where this piece starts in its line, and how wide the whole line is.
    start: usize,
    line: usize,
}

/// Width of a line once scaled to the reader's height.
pub(super) fn width(crop: &RgbImage) -> usize {
    (HEIGHT * crop.width() as usize).div_ceil(crop.height() as usize)
}

/// Reading effort of a line. Short lines are padded, so they cost as much as this width.
pub(super) fn work(crop: &RgbImage) -> u64 {
    width(crop).max(MIN_WIDTH) as u64
}

pub(super) fn prepare(crop: &RgbImage) -> Result<Vec<Tile>> {
    let width = width(crop);
    if width == 0 || width * HEIGHT > 40_000_000 {
        bail!("normalized reader line exceeds pixel budget");
    }
    let line = image::imageops::resize(crop, width as u32, HEIGHT as u32, FilterType::Triangle);
    if width <= MAX_WIDTH {
        return Ok(vec![Tile {
            image: line,
            owned: 0..width,
            start: 0,
            line: width,
        }]);
    }
    Ok(ranges(width)
        .into_iter()
        .map(|(window, owned)| Tile {
            image: image::imageops::crop_imm(
                &line,
                window.start as u32,
                0,
                (window.end - window.start) as u32,
                HEIGHT as u32,
            )
            .to_image(),
            owned: owned.start - window.start..owned.end - window.start,
            start: window.start,
            line: width,
        })
        .collect())
}

/// Rounds a batch up to one of a few widths, at most a quarter wider. The graphics
/// driver prepares the reader again for each new width, which takes seconds on
/// integrated graphics, so widths should repeat from one screen to the next.
fn batch_width(widest: usize) -> usize {
    let mut base = MIN_WIDTH;
    while base * 2 < widest {
        base *= 2;
    }
    let step = base / 4;
    base + widest.saturating_sub(base).div_ceil(step) * step
}

/// The order lines are read in, given their scaled widths.
pub(super) fn widest_first(widths: &[usize]) -> Vec<usize> {
    let mut order = (0..widths.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| std::cmp::Reverse(widths[index]));
    order
}

/// How many lines a full batch holds when its widest line has this width.
pub(super) fn batch_size(widest: usize) -> usize {
    (BATCH_WIDTH / batch_width(widest)).clamp(1, BATCH)
}

/// How lines are put together for the model.
#[derive(Clone, Copy)]
pub(super) enum Sizes {
    /// Full batches in a few widths, for a graphics card.
    Batched,
    /// One line at a time in the same widths, for a processor that reads several of
    /// them at once.
    Single,
    /// One line at a time in its own width. Padding costs as much as text.
    Exact,
}

impl Sizes {
    /// Groups lines of similar width, given their scaled widths, longest first.
    pub fn batches(self, widths: &[usize]) -> Vec<Vec<usize>> {
        let order = widest_first(widths);
        let mut batches = Vec::new();
        let mut waiting = order.as_slice();
        while let Some(&longest) = waiting.first() {
            let size = match self {
                Self::Batched => batch_size(widths[longest]),
                Self::Single | Self::Exact => 1,
            };
            let (batch, later) = waiting.split_at(size.min(waiting.len()));
            batches.push(batch.to_vec());
            waiting = later;
        }
        batches
    }

    /// Most pieces of split lines one pass may read. A batch of whole lines always fits.
    pub fn pieces(self, widest: usize) -> usize {
        match self {
            Self::Batched => BATCH_WIDTH.div_ceil(batch_width(widest)).min(BATCH),
            Self::Single | Self::Exact => 1,
        }
    }

    /// The width of a pass whose widest line has this width.
    pub fn width(self, widest: usize) -> usize {
        match self {
            Self::Batched | Self::Single => batch_width(widest),
            Self::Exact => widest.max(HEIGHT).next_multiple_of(STEP),
        }
    }
}

fn ranges(width: usize) -> Vec<(Range<usize>, Range<usize>)> {
    if width <= MAX_WIDTH {
        return vec![(0..width, 0..width)];
    }
    (0..width)
        .step_by(CORE)
        .map(|start| {
            let end = (start + CORE).min(width);
            (
                start.saturating_sub(CONTEXT)..(end + CONTEXT).min(width),
                start..end,
            )
        })
        .collect()
}

impl Tile {
    pub fn owns_step(&self, step: usize, steps: usize, padded_width: usize) -> bool {
        // Keep a single spatial owner per timestep. Context supplies boundary
        // glyph evidence; it is never appended twice or text-deduplicated.
        let center = (2 * step + 1) * padded_width;
        center >= 2 * self.owned.start * steps && center < 2 * self.owned.end * steps
    }

    /// Where a timestep stands in the whole line, from 0 to 1.
    pub fn place(&self, step: usize, steps: usize, padded_width: usize) -> f32 {
        let center = (step as f32 + 0.5) * padded_width as f32 / steps as f32;
        (self.start as f32 + center) / self.line as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_widths_repeat_and_stay_within_a_quarter() {
        assert_eq!(
            [1, 320, 321, 640, 641, MAX_WIDTH].map(batch_width),
            [320, 320, 400, 640, 800, MAX_WIDTH]
        );
        let widths = (MIN_WIDTH..=MAX_WIDTH).map(batch_width);
        assert!(
            (MIN_WIDTH..=MAX_WIDTH)
                .zip(widths.clone())
                .all(|(widest, width)| { width >= widest && width * 4 <= widest * 5 })
        );
        assert_eq!(widths.collect::<std::collections::HashSet<_>>().len(), 14);
    }

    #[test]
    fn batches_hold_every_line_once_and_bound_their_work() {
        let widths = (0..200).map(|i| 40 + i * 37).collect::<Vec<_>>();
        let batches = Sizes::Batched.batches(&widths);
        let mut lines = batches.concat();
        assert!(lines.is_sorted_by_key(|&line| std::cmp::Reverse(widths[line])));
        lines.sort_unstable();
        assert_eq!(lines, (0..widths.len()).collect::<Vec<_>>());
        for batch in &batches {
            let padded = batch.len() * batch_width(widths[batch[0]]);
            assert!(batch.len() <= BATCH && (padded <= BATCH_WIDTH || batch.len() == 1));
            assert!(
                widths[batch[0]] > MAX_WIDTH
                    || batch.len() <= Sizes::Batched.pieces(widths[batch[0]])
            );
        }
    }

    #[test]
    fn a_processor_reads_single_lines_longest_first() {
        for sizes in [Sizes::Single, Sizes::Exact] {
            assert_eq!(sizes.batches(&[50, 700, 90]), [[1], [2], [0]]);
        }
        assert_eq!(
            [1, 90, 700].map(|width| Sizes::Single.width(width)),
            [320, 320, 800]
        );
        assert_eq!(
            [1, 90, 700].map(|width| Sizes::Exact.width(width)),
            [64, 96, 704]
        );
    }

    #[test]
    fn bounded_windows_own_every_pixel_once() {
        assert_eq!(Sizes::Batched.pieces(MAX_WIDTH), 4);
        for width in [1, 3200, 3201, 4029, 65536, 393216] {
            let mut next = 0;
            for (window, owned) in ranges(width) {
                assert_eq!(owned.start, next);
                assert!(window.start <= owned.start && window.end >= owned.end);
                assert!(window.end - window.start <= MAX_WIDTH);
                next = owned.end;
            }
            assert_eq!(next, width);
        }
    }

    #[test]
    fn padding_and_context_have_no_output_ownership() {
        let tile = Tile {
            image: RgbImage::new(16, 48),
            owned: 4..12,
            start: 84,
            line: 100,
        };
        let owned = (0..8)
            .filter(|&step| tile.owns_step(step, 8, 32))
            .collect::<Vec<_>>();
        assert_eq!(owned, [1, 2]);
        assert_eq!(tile.place(1, 8, 32), 0.9);
    }
}
