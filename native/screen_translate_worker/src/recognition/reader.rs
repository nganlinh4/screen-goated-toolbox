use anyhow::{Context, Result, bail};
use image::RgbImage;
use sgt_screen_text_detector_protocol::{
    recognition::{Completion, Reading},
    stream::Region,
};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::channel,
    },
    thread,
    time::Instant,
};

use super::catalog::ReaderSpec;
use super::decoder::{Decoder, reverse_directional};
use super::lines::{self, BATCH, HEIGHT, Sizes, Tile};
use crate::engine::{Engine, Input, Outputs, Role, Runner};

pub(super) struct Reader {
    runners: Vec<Runner>,
    sizes: Sizes,
    characters: Vec<String>,
    reverse: bool,
}

/// The lines one reader has to settle.
pub(super) struct Work<'a> {
    pub capture_id: u64,
    pub crops: &'a [&'a RgbImage],
    pub regions: &'a [Region],
    pub cancel: &'a AtomicBool,
    /// No batch starts later; the lines it would have read are reported as unread.
    pub until: Instant,
}

/// Character tokens in model output order, before the blank and space entries.
pub(super) fn configured_dictionary(root: &Path, spec: &ReaderSpec) -> Result<Option<Vec<String>>> {
    let Some(config) = &spec.config else {
        return Ok(None);
    };
    let value: serde_yaml::Value =
        serde_yaml::from_slice(&std::fs::read(super::catalog::file(root, config)?)?)?;
    value["PostProcess"]["character_dict"]
        .as_sequence()
        .context("missing reader dictionary")?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .context("invalid dictionary token")
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

impl Reader {
    pub(super) fn characters(&self) -> &[String] {
        &self.characters
    }

    pub(super) fn load(engine: &Engine, root: &Path, spec: &ReaderSpec) -> Result<Self> {
        let model = super::catalog::file(root, &spec.model)?;
        let dictionary = match configured_dictionary(root, spec)? {
            Some(dictionary) => dictionary,
            None => super::metadata::entry(&model, "character")?
                .context("reader model is missing its character dictionary")?
                .lines()
                .map(str::to_owned)
                .collect(),
        };
        let characters = std::iter::once(String::new())
            .chain(dictionary)
            .chain(std::iter::once(" ".into()))
            .collect::<Vec<_>>();
        if characters.len() < 3 {
            bail!("reader dictionary is empty");
        }
        Ok(Self {
            runners: engine.open(&model, Role::Reader)?,
            sizes: match (engine.is_processor(), &spec.config) {
                (false, _) => Sizes::Batched,
                // The readers for one script were trained on padded lines.
                (true, Some(_)) => Sizes::Single,
                (true, None) => Sizes::Exact,
            },
            characters,
            reverse: spec.reverse,
        })
    }

    /// Prepares the graphics driver for a full batch of ordinary lines.
    pub(super) fn warm(&mut self) -> Result<()> {
        if let (Sizes::Batched, [runner, ..]) = (self.sizes, self.runners.as_mut_slice()) {
            let width = lines::BATCH_WIDTH / BATCH;
            let input = Input {
                name: "x",
                shape: &[BATCH, 3, HEIGHT, width],
                values: &vec![0.0; BATCH * 3 * HEIGHT * width],
            };
            runner.run(&[input], |_| Ok(()))?;
        }
        Ok(())
    }

    /// Reads the longest lines first, as many batches at once as the engine can run.
    pub(super) fn recognize(
        &mut self,
        work: &Work<'_>,
        mut emit: impl FnMut(&Completion) -> Result<()>,
    ) -> Result<()> {
        // Plan from geometry, retaining every admitted region. Sorting reduces padding
        // and delivers text-rich strips before isolated narrow marks; completion
        // identity does not depend on batch order.
        let widths = work.crops.iter().map(|crop| lines::width(crop));
        let batches = self.sizes.batches(&widths.collect::<Vec<_>>());
        let (characters, sizes) = (self.characters.as_slice(), self.sizes);
        let next = AtomicUsize::new(0);
        thread::scope(|scope| {
            let (done, finished) = channel();
            for runner in self.runners.iter_mut().take(batches.len()) {
                let (done, next, batches) = (done.clone(), &next, &batches);
                scope.spawn(move || {
                    let mut pass = Pass {
                        runner,
                        sizes,
                        characters,
                        input: Vec::new(),
                    };
                    while let Some(batch) = batches.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let texts = (Instant::now() < work.until)
                            .then(|| pass.read(batch, work))
                            .transpose();
                        // Nobody listens any more after an error or a cancellation.
                        if done.send((batch, texts)).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(done);
            for (batch, texts) in finished {
                check_cancel(work.cancel)?;
                let texts = texts?.map(|texts| texts.into_iter().map(Some).collect());
                let texts = texts.unwrap_or_else(|| vec![None; batch.len()]);
                for (&line, text) in batch.iter().zip(texts) {
                    let region = &work.regions[line];
                    emit(&match text {
                        Some(text) => self::completion(work.capture_id, region, text, self.reverse),
                        None => unread(work.capture_id, region),
                    })?;
                }
            }
            check_cancel(work.cancel)
        })
    }
}

/// One runner working through batches.
struct Pass<'a> {
    runner: &'a mut Runner,
    sizes: Sizes,
    characters: &'a [String],
    input: Vec<f32>,
}

impl Pass<'_> {
    fn read(&mut self, batch: &[usize], work: &Work<'_>) -> Result<Vec<String>> {
        check_cancel(work.cancel)?;
        let mut tiles = Vec::new();
        for (index, &line) in batch.iter().enumerate() {
            let prepared = lines::prepare(work.crops[line])?.into_iter();
            tiles.extend(prepared.map(|tile| (index, tile)));
        }
        let mut readings = vec![Decoder::default(); batch.len()];
        for tiles in tiles.chunks(self.sizes.pieces(widest(&tiles))) {
            check_cancel(work.cancel)?;
            let width = self.sizes.width(widest(tiles));
            self.fill(tiles, width);
            let input = Input {
                name: "x",
                shape: &[tiles.len(), 3, HEIGHT, width],
                values: &self.input,
            };
            let characters = self.characters;
            self.runner.run(&[input], |outputs| {
                decode(outputs, tiles, width, characters, &mut readings)
            })?;
        }
        Ok(readings.into_iter().map(|reading| reading.text).collect())
    }

    fn fill(&mut self, tiles: &[(usize, Tile)], width: usize) {
        let plane = HEIGHT * width;
        self.input.clear();
        self.input.resize(tiles.len() * 3 * plane, 0.0);
        for ((_, tile), planes) in tiles.iter().zip(self.input.chunks_exact_mut(3 * plane)) {
            for (x, y, pixel) in tile.image.enumerate_pixels() {
                for channel in 0..3 {
                    planes[channel * plane + y as usize * width + x as usize] =
                        f32::from(pixel[2 - channel]) / 127.5 - 1.0;
                }
            }
        }
    }
}

fn widest(tiles: &[(usize, Tile)]) -> usize {
    let widths = tiles.iter().map(|(_, tile)| tile.image.width() as usize);
    widths.max().unwrap_or(0)
}

/// Adds what the model saw in each tile to the reading of its line. A compact model
/// returns only its best few characters per step, with their numbers as second output.
fn decode(
    outputs: &Outputs<'_>,
    tiles: &[(usize, Tile)],
    width: usize,
    characters: &[String],
    readings: &mut [Decoder],
) -> Result<()> {
    let (shape, scores) = outputs.scores(0)?;
    let compact = outputs.len() == 2;
    let expected = if compact { 3 } else { characters.len() as i64 };
    if shape.len() != 3 || shape[0] != tiles.len() as i64 || shape[1] <= 0 || shape[2] != expected {
        bail!("reader returned an invalid batch shape");
    }
    let (steps, classes) = (shape[1] as usize, shape[2] as usize);
    let best = compact.then(|| outputs.tokens(1)).transpose()?;
    if best.as_ref().is_some_and(|(other, _)| *other != shape) {
        bail!("invalid compact reader indices");
    }
    for (place, row) in scores.chunks_exact(classes).enumerate() {
        let (index, tile) = &tiles[place / steps];
        if !tile.owns_step(place % steps, steps, width) {
            continue;
        }
        if let Some((_, tokens)) = best {
            if row.iter().any(|score| !score.is_finite()) {
                bail!("invalid compact reader scores");
            }
            let token = usize::try_from(tokens[place * classes])?;
            readings[*index].token(token, characters)?;
        } else {
            readings[*index].push(row, characters)?;
        }
    }
    Ok(())
}

fn completion(capture_id: u64, region: &Region, text: String, reverse: bool) -> Completion {
    let text = if reverse {
        reverse_directional(&text)
    } else {
        text
    };
    let text = text.trim();
    Completion {
        capture_id,
        region_id: region.id,
        reading: if text.is_empty() {
            Reading::Unresolved("reader produced no text".into())
        } else {
            Reading::Text(text.to_owned())
        },
    }
}

/// The answer for a line that reading time ran out for. The host keeps its pixels.
pub(super) fn unread(capture_id: u64, region: &Region) -> Completion {
    Completion {
        capture_id,
        region_id: region.id,
        reading: Reading::Unresolved("reading time ran out".into()),
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        bail!("capture cancelled");
    }
    Ok(())
}
