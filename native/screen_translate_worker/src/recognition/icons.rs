//! Tells icons from characters.
//!
//! The locator reports most icons of a menu or toolbar as text, and a reader always finds
//! a character in them: a magnifying glass becomes "Q", a bell "0". The host must not
//! even hear of them, because one box without text keeps its whole unit untranslated.

use super::{catalog, decoder::Seen};
use crate::engine::{Engine, Input, Role, Runner};
use anyhow::{Result, bail};
use image::RgbImage;
use sgt_screen_text_detector_protocol::stream::Region;
use std::path::Path;

/// Width and height of the two views the model sees of a box.
const SIDE: usize = 32;
/// Points averaged along each side of a view's pixel.
const POINTS: usize = 3;
/// The second view shows this many times the size of the box, with its neighbors.
const AROUND: f32 = 5.0;
/// Icons are about as wide as they are high. Longer boxes hold words.
const LONGEST: f32 = 2.2;
const BATCH: usize = 32;
/// The chance from which a box is an icon whatever a reader sees in it.
const ICON: f32 = 0.98;
/// The chance from which it is one unless the reader contradicts.
const DOUBTFUL: f32 = 0.9;
/// A reader rarely sees more characters than this in an icon, so more prove text.
const MOST_CHARACTERS: usize = 2;
/// A reader is this sure of most single characters, but of one icon in fifteen.
const CERTAIN: f32 = 0.97;

/// The places of the regions that look drawn.
#[derive(Default)]
pub(super) struct Drawn {
    pub icons: Vec<usize>,
    /// The general reader has to look at these as well.
    pub doubtful: Vec<usize>,
}

/// Whether the general reader saw text in a doubtful box.
pub(super) fn is_text(seen: &[Seen]) -> bool {
    let certain = !seen.is_empty() && seen.iter().all(|one| one.score >= CERTAIN);
    certain || seen.len() > MOST_CHARACTERS
}

pub(super) struct Icons {
    model: Runner,
}

impl Icons {
    pub(super) fn load(engine: &Engine, root: &Path, model: &str) -> Result<Self> {
        let model = catalog::file(root, model)?;
        let mut icons = Self {
            model: engine.open_one(&model, Role::Classifier(1))?,
        };
        icons.chances(&[0.0; 2 * SIDE * SIDE])?;
        Ok(icons)
    }

    pub(super) fn find(&mut self, image: &RgbImage, regions: &[Region]) -> Result<Drawn> {
        let compact = (0..regions.len())
            .filter_map(|index| Some((index, Square::around(&regions[index])?)))
            .collect::<Vec<_>>();
        let mut drawn = Drawn::default();
        for batch in compact.chunks(BATCH) {
            let mut views = Vec::with_capacity(batch.len() * 2 * SIDE * SIDE);
            for (_, square) in batch {
                square.draw(image, 1.0, &mut views);
                square.draw(image, AROUND, &mut views);
            }
            for ((index, _), chance) in batch.iter().zip(self.chances(&views)?) {
                if chance >= ICON {
                    drawn.icons.push(*index);
                } else if chance >= DOUBTFUL {
                    drawn.doubtful.push(*index);
                }
            }
        }
        Ok(drawn)
    }

    fn chances(&mut self, views: &[f32]) -> Result<Vec<f32>> {
        let count = views.len() / (2 * SIDE * SIDE);
        let input = Input {
            name: "views",
            shape: &[count, 2, SIDE, SIDE],
            values: views,
        };
        self.model.run(&[input], |outputs| {
            let (_, chances) = outputs.scores(0)?;
            if chances.len() != count || chances.iter().any(|one| !one.is_finite()) {
                bail!("invalid icon classifier output");
            }
            Ok(chances.to_vec())
        })
    }
}

/// The square that a compact box fits in.
struct Square {
    center: [f32; 2],
    side: f32,
}

impl Square {
    fn around(region: &Region) -> Option<Self> {
        let q = region.quad;
        let edge = |a: usize, b: usize| (q[a][0] - q[b][0]).hypot(q[a][1] - q[b][1]);
        let (width, height) = (edge(0, 1).max(edge(3, 2)), edge(0, 3).max(edge(1, 2)));
        let side = width.max(height);
        (side <= LONGEST * width.min(height).max(1.0)).then(|| Self {
            center: [0, 1].map(|axis| q.iter().map(|point| point[axis]).sum::<f32>() / 4.0),
            side,
        })
    }

    /// Appends a gray view of the square, or of its surroundings, in rows.
    fn draw(&self, image: &RgbImage, times: f32, views: &mut Vec<f32>) {
        let side = self.side * times;
        let spots = |axis: usize, length: u32| {
            std::array::from_fn::<_, { SIDE * POINTS }, _>(|step| {
                let step = (step as f32 + 0.5) / (SIDE * POINTS) as f32 - 0.5;
                let at = self.center[axis] + step * side - 0.5;
                let at = at.clamp(0.0, (length - 1) as f32);
                let first = at as u32;
                (first, (first + 1).min(length - 1), at.fract())
            })
        };
        let (xs, ys) = (spots(0, image.width()), spots(1, image.height()));
        let point = |&(x, next_x, right): &(u32, u32, f32), &(y, next_y, low): &(u32, u32, f32)| {
            let row = |y| gray(image, x, y) * (1.0 - right) + gray(image, next_x, y) * right;
            row(y) * (1.0 - low) + row(next_y) * low
        };
        for rows in ys.as_chunks::<POINTS>().0 {
            for columns in xs.as_chunks::<POINTS>().0 {
                let points = rows
                    .iter()
                    .flat_map(|y| columns.iter().map(move |x| (x, y)));
                let sum = points.map(|(x, y)| point(x, y)).sum::<f32>();
                views.push(sum / (POINTS * POINTS) as f32);
            }
        }
    }
}

fn gray(image: &RgbImage, x: u32, y: u32) -> f32 {
    let [red, green, blue] = image.get_pixel(x, y).0.map(f32::from);
    0.299 * red + 0.587 * green + 0.114 * blue
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn region(left: f32, top: f32, right: f32, bottom: f32) -> Region {
        Region {
            id: 1,
            confidence: 1.0,
            quad: [[left, top], [right, top], [right, bottom], [left, bottom]],
        }
    }

    #[test]
    fn a_drawn_box_stays_when_the_reader_is_certain_or_sees_a_word() {
        let seen = |scores: &[f32]| {
            let one = |&score| Seen {
                character: "a".into(),
                score,
                at: 0.5,
            };
            scores.iter().map(one).collect::<Vec<_>>()
        };
        assert!(is_text(&seen(&[0.99])));
        assert!(is_text(&seen(&[0.4, 0.3, 0.5])));
        assert!(!is_text(&seen(&[0.99, 0.6])));
        assert!(!is_text(&seen(&[0.9])));
        assert!(!is_text(&[]));
    }

    #[test]
    fn only_compact_boxes_can_be_icons() {
        assert!(Square::around(&region(0.0, 0.0, 40.0, 20.0)).is_some());
        assert!(Square::around(&region(0.0, 0.0, 20.0, 40.0)).is_some());
        assert!(Square::around(&region(0.0, 0.0, 60.0, 20.0)).is_none());
        let square = Square::around(&region(10.0, 20.0, 50.0, 40.0)).unwrap();
        assert_eq!((square.center, square.side), ([30.0, 30.0], 40.0));
    }

    #[test]
    fn views_keep_their_place_and_repeat_the_border_outside_the_screen() {
        let image = RgbImage::from_fn(64, 64, |x, _| Rgb([if x < 32 { 0 } else { 200 }; 3]));
        let square = Square::around(&region(16.0, 16.0, 48.0, 48.0)).unwrap();
        let mut views = Vec::new();
        square.draw(&image, 1.0, &mut views);
        square.draw(&image, AROUND, &mut views);
        assert_eq!(views.len(), 2 * SIDE * SIDE);
        for view in views.as_chunks::<{ SIDE * SIDE }>().0 {
            let row = &view[5 * SIDE..6 * SIDE];
            assert!(row[..14].iter().all(|&value| value < 1.0));
            assert!(row[18..].iter().all(|&value| (value - 200.0).abs() < 0.01));
        }
    }
}
