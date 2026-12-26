//! What is written in a window, read from its picture by Windows itself.
//!
//! Games, 3D programs and drawings on a page name nothing they show, and the
//! model's idea of a place is off by 100 pixels and more. Text recognition
//! finds the same word to the pixel, on this computer.

use std::borrow::Cow;
use std::ops::Range;

use anyhow::{Context, Result, anyhow, ensure};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrResult, OcrWord};
use windows::Security::Cryptography::CryptographicBuffer;

use super::Control;
use super::capture::{Area, copy_bgra};
use super::windows::Window;
use crate::overlay::screen_record::print_window;

pub(super) const KIND: &str = sgt_control_core::eyes_shared::WRITTEN_KIND;
/// After every kind of real control.
const RANK: usize = 100;
/// Above this many pixels letters are large enough already.
const MOST_PIXELS: i32 = 12_000_000;
/// Less than this in one strip is not worth a thread.
const STRIP_ROWS: i32 = 170;
const MOST_STRIPS: i32 = 6;
/// Rows that neighbours both read, as high as large letters.
const SHARED_ROWS: i32 = 40;
/// A gap this wide, in letter heights, separates two labels.
const LABEL_GAP: f32 = 0.9;

struct Word {
    text: String,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

/// What our own drawings, the orb and its words cover on the desktop.
pub(super) struct Ours(Vec<Area>);

impl Ours {
    pub(super) fn now() -> Self {
        Self(crate::overlay::computer_control::orb::covered())
    }

    pub(super) fn cover(&self, point: (i32, i32)) -> bool {
        self.0.iter().any(|area| area.contains(point))
    }

    pub(super) fn touch(&self, area: Area) -> bool {
        self.0.iter().any(|own| !own.clipped_to(area).is_empty())
    }
}

/// The labels in `window`, wherever they are drawn. The window draws itself for
/// this, so nothing that lies over it is in the picture.
pub(super) fn labels(window: &Window) -> Result<Vec<Control>> {
    let area = window.drawn_area();
    ensure!(!area.is_empty(), "the window has no size");
    let (zoom, size) = enlarged(area);
    match print_window(window.handle(), (area.width, area.height), size) {
        Some(pixels) => {
            let row = size.0 as usize * 4;
            let part = |strip: &Strip| {
                let rows = strip.top as usize * row..strip.bottom as usize * row;
                Ok(Cow::Borrowed(&pixels[rows]))
            };
            recognize_labels(part, area, size, zoom)
        }
        None => labels_in(window.area),
    }
}

/// OCR labels directly from live rendered screen pixels inside `area` (works
/// reliably on GPU-composited `<canvas>`, WebGL games, and cross-origin
/// iframes). What the assistant itself wrote there is left out.
pub(super) fn labels_in(area: Area) -> Result<Vec<Control>> {
    ensure!(!area.is_empty(), "the area has no size");
    let (zoom, size) = enlarged(area);
    // Enlarging takes as long as reading, so every strip does its own.
    let part = |strip: &Strip| {
        let rows = strip.bottom - strip.top;
        let area = Area {
            top: area.top + strip.top / zoom,
            height: rows / zoom,
            ..area
        };
        let pixels = copy_bgra(area, size.0, rows).context("copy the screen area")?;
        Ok(Cow::Owned(pixels))
    };
    let mut labels = recognize_labels(part, area, size, zoom)?;
    let ours = Ours::now();
    labels.retain(|label| !ours.cover(label.area.center()));
    Ok(labels)
}

/// Small letters are read at double size.
fn enlarged(area: Area) -> (i32, (i32, i32)) {
    let zoom = match area.width * area.height * 4 <= MOST_PIXELS {
        true => 2,
        false => 1,
    };
    (zoom, (area.width * zoom, area.height * zoom))
}

/// Recognition uses one processor core for each picture, so the strips of a
/// large one are read side by side.
fn recognize_labels<'a>(
    pixels: impl Fn(&Strip) -> Result<Cow<'a, [u8]>> + Sync,
    area: Area,
    (width, height): (i32, i32),
    zoom: i32,
) -> Result<Vec<Control>> {
    let labels_in_strip = |strip: Strip| {
        let reading = recognize(&pixels(&strip)?, width, strip.bottom - strip.top)?;
        let area = Area {
            top: area.top + strip.top / zoom,
            ..area
        };
        let is_ours = |label: &Control| {
            let middle = (label.area.center().1 - area.top) * zoom + strip.top;
            strip.own.contains(&middle)
        };
        let mut labels = labels_of(&reading, area, zoom)?;
        labels.retain(is_ours);
        Ok(labels)
    };
    let found = std::thread::scope(|scope| {
        let threads: Vec<_> = strips(height, zoom)
            .into_iter()
            .map(|strip| scope.spawn(|| labels_in_strip(strip)))
            .collect();
        let labels = threads.into_iter().map(|thread| thread.join());
        labels
            .map(|labels| labels.unwrap_or_else(|_| Err(anyhow!("recognition broke off"))))
            .collect::<Result<Vec<Vec<Control>>>>()
    })?;
    let mut labels = found.concat();
    labels.sort_by_key(|label| (label.area.top / label.area.height.max(1), label.area.left));
    Ok(labels)
}

#[derive(Debug, PartialEq)]
struct Strip {
    /// What it reads, a little more than its own part: a line on the border is
    /// whole in the strip that has its middle.
    top: i32,
    bottom: i32,
    own: Range<i32>,
}

fn strips(height: i32, zoom: i32) -> Vec<Strip> {
    let count = (height / (STRIP_ROWS * zoom)).clamp(1, MOST_STRIPS);
    let edge = |at: i32| height * at / count;
    (0..count)
        .map(|at| {
            let own = match at + 1 == count {
                true => edge(at)..i32::MAX,
                false => edge(at)..edge(at + 1),
            };
            // Whole pixels of the screen, also when they are enlarged.
            let top = (edge(at) - SHARED_ROWS * zoom).max(0) / zoom * zoom;
            let bottom = (edge(at + 1) + SHARED_ROWS * zoom).min(height);
            Strip { top, bottom, own }
        })
        .collect()
}

fn labels_of(reading: &OcrResult, area: Area, zoom: i32) -> Result<Vec<Control>> {
    let mut labels = Vec::new();
    for line in reading.Lines()? {
        let words = line.Words()?.into_iter().map(|word| read(&word));
        for label in split(words.collect::<Result<Vec<Word>>>()?) {
            labels.push(control(&label, area, zoom as f32));
        }
    }
    Ok(labels)
}

fn recognize(pixels: &[u8], width: i32, height: i32) -> Result<OcrResult> {
    let buffer = CryptographicBuffer::CreateFromByteArray(pixels)?;
    let picture =
        SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, width, height)?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    Ok(engine.RecognizeAsync(&picture)?.join()?)
}

fn read(word: &OcrWord) -> Result<Word> {
    let place = word.BoundingRect()?;
    Ok(Word {
        text: word.Text()?.to_string(),
        left: place.X,
        top: place.Y,
        right: place.X + place.Width,
        bottom: place.Y + place.Height,
    })
}

/// A row of buttons is read as one line; the gaps tell its labels apart.
fn split(words: Vec<Word>) -> Vec<Vec<Word>> {
    let mut labels: Vec<Vec<Word>> = Vec::new();
    for word in words {
        match labels.last_mut() {
            Some(label) if belongs(&label[label.len() - 1], &word) => label.push(word),
            _ => labels.push(vec![word]),
        }
    }
    labels
}

fn belongs(before: &Word, word: &Word) -> bool {
    let height = (before.bottom - before.top).max(word.bottom - word.top);
    word.left - before.right < height * LABEL_GAP
}

fn control(label: &[Word], window: Area, zoom: f32) -> Control {
    let edge = |of: fn(&Word) -> f32, pick: fn(f32, f32) -> f32| {
        (label.iter().map(of).reduce(pick).unwrap_or_default() / zoom).round() as i32
    };
    let (left, top) = (edge(|w| w.left, f32::min), edge(|w| w.top, f32::min));
    let (right, bottom) = (edge(|w| w.right, f32::max), edge(|w| w.bottom, f32::max));
    let words: Vec<&str> = label.iter().map(|word| word.text.as_str()).collect();
    Control {
        name: words.join(" "),
        kind: KIND.to_string(),
        rank: RANK,
        area: Area {
            left: window.left + left,
            top: window.top + top,
            width: right - left,
            height: bottom - top,
        },
        enabled: true,
        ..Control::default()
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::COINIT_MULTITHREADED;

    use super::*;
    use crate::com_scope::ComScope;

    fn word(text: &str, left: f32, right: f32) -> Word {
        Word {
            text: text.to_string(),
            left,
            top: 20.0,
            right,
            bottom: 40.0,
        }
    }

    #[test]
    fn strips_share_their_borders_and_leave_nothing_out() {
        assert_eq!(strips(300, 2).len(), 1);
        for (height, zoom) in [(2160, 2), (1080, 1), (1441, 2)] {
            let strips = strips(height, zoom);
            assert!(strips.len() > 1);
            assert_eq!((strips[0].top, strips[0].own.start), (0, 0));
            assert_eq!(strips.last().unwrap().bottom, height);
            for pair in strips.windows(2) {
                assert_eq!(pair[0].own.end, pair[1].own.start);
                assert!(pair[0].bottom - pair[1].top >= SHARED_ROWS * zoom);
                assert_eq!(pair[1].top % zoom, 0);
            }
        }
    }

    #[test]
    fn reading_goes_on_after_the_thread_that_began_it_has_ended() {
        for _ in 0..12 {
            std::thread::spawn(|| {
                let _com = ComScope::enter(COINIT_MULTITHREADED).unwrap();
                recognize(&[255; 200 * 80 * 4], 200, 80).unwrap();
            })
            .join()
            .unwrap();
        }
    }

    #[test]
    fn our_own_words_are_told_from_those_of_the_program() {
        let area = |left, width| Area {
            left,
            top: 0,
            width,
            height: 100,
        };
        let ours = Ours(vec![area(500, 200)]);
        assert!(ours.cover((600, 50)));
        assert!(!ours.cover((400, 50)));
        assert!(ours.touch(area(0, 501)));
        assert!(!ours.touch(area(0, 500)));
    }

    #[test]
    fn a_menu_bar_read_as_one_line_becomes_its_labels() {
        let line = vec![
            word("File", 0.0, 40.0),
            word("Texture", 90.0, 150.0),
            word("Paint", 158.0, 200.0),
        ];
        let window = Area {
            left: 100,
            top: 10,
            width: 500,
            height: 500,
        };
        let labels: Vec<Control> = split(line)
            .iter()
            .map(|label| control(label, window, 2.0))
            .collect();
        let names: Vec<&str> = labels.iter().map(|label| label.name.as_str()).collect();
        assert_eq!(names, ["File", "Texture Paint"]);
        assert_eq!(
            labels[1].area,
            Area {
                left: 145,
                top: 20,
                width: 55,
                height: 10,
            }
        );
    }
}
