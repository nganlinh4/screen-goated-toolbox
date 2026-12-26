//! Pictures: taking them, keeping them as files, and putting them before the
//! user and before the brain.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use windows::Win32::Foundation::HWND;

use super::things::{Thing, window_with};
use super::{Native, text, value};
use crate::overlay::computer_control::eyes::{Area, Pixels, Portrait, Use, Window};
use crate::overlay::computer_control::hands::Picture;
use crate::overlay::computer_control::stage;
use crate::overlay::utils::clipboard::copy_image_with_sequence;

const FOLDER: &str = "sgt-control";
const KEPT_FOR: Duration = Duration::from_secs(24 * 3600);
/// More than this many would crowd out what else the brain has to read.
const MOST_SEEN: usize = 8;
const SEEN_PIXELS: u32 = 1280;
const SEEN_QUALITY: f32 = 0.85;
const MOST_SHOWN: usize = 12;
const SHOWN_QUALITY: f32 = 0.92;
const PAPER_QUALITY: f32 = 0.95;
const SCROLLING_TAKES: Duration = Duration::from_millis(350);
const MOST_NAME_CHARS: usize = 60;

impl Native<'_> {
    pub(super) fn capture(&mut self, with: &Value) -> Result<Value> {
        let mut things = self.things_in(with)?;
        if things.is_empty() {
            let area = crate::overlay::computer_control::eyes::screen_in_use()?.area;
            let name = "screen".to_string();
            things.push(Thing::Place {
                area,
                name,
                window: None,
            });
        }
        let (many, wanted) = (things.len() > 1, text(with, "path"));
        let mut paths = Vec::new();
        for (thing, pixels) in self.shots(things)? {
            let path = save(&pixels, wanted, thing.name(), many)?;
            self.keep_in_sight(&path)?;
            paths.push(path.to_string_lossy().into_owned());
        }
        value(Ok(paths.into()))
    }

    pub(super) fn copy_picture(&mut self, with: &Value) -> Result<Value> {
        let things = self.things_in(with)?;
        let (thing, pixels) = self.shots(things)?.pop().context("nothing was given")?;
        copy_image_with_sequence(&pixels.png()?, HWND::default())?;
        value(Ok(format!(
            "The picture of {:?}, {}x{} pixels, is on the clipboard.",
            thing.name(),
            pixels.width,
            pixels.height
        )
        .into()))
    }

    fn shots(&self, things: Vec<Thing>) -> Result<Vec<(Thing, Pixels)>> {
        // The things on one page come from one picture of it.
        let mut latest: Option<(isize, Portrait)> = None;
        let mut shots = Vec::new();
        for thing in things {
            self.pause(Duration::ZERO)?;
            let pixels = self
                .shot(&thing, &mut latest)
                .with_context(|| format!("no picture of {:?}", thing.name()))?;
            shots.push((thing, pixels));
        }
        Ok(shots)
    }

    fn shot(&self, thing: &Thing, latest: &mut Option<(isize, Portrait)>) -> Result<Pixels> {
        let (window, area) = match thing {
            Thing::Window(window) => return Ok(window.portrait()?.whole()),
            Thing::Place {
                area, window: None, ..
            } => return Pixels::of_screen(*area),
            Thing::Place {
                area,
                window: Some(window),
                ..
            } => (window.clone(), *area),
            Thing::Held { hold, .. } => {
                let window = window_with(hold.window).context("its window is closed")?;
                let place = || hold.place().context("it is gone from the screen");
                let (mut area, mut in_view) = place()?;
                if !(in_view && is_whole(area, &window)) && hold.put_to_use(Use::Reveal).is_ok() {
                    self.pause(SCROLLING_TAKES)?;
                    *latest = None;
                    (area, in_view) = place()?;
                }
                if !in_view {
                    bail!("it is out of view and cannot be scrolled to");
                }
                (window, area)
            }
        };
        let handle = window.handle_raw();
        if latest.as_ref().is_none_or(|(known, _)| *known != handle) {
            *latest = Some((handle, window.portrait()?));
        }
        let (_, portrait) = latest.as_ref().context("the window has no picture")?;
        portrait.part(area)
    }

    /// The brain sees with its next thought what this program made.
    fn keep_in_sight(&mut self, path: &Path) -> Result<()> {
        if self.pictures.len() < MOST_SEEN {
            self.pictures.push(Picture {
                label: format!("Picture file {}", path.display()),
                jpeg: Pixels::read(path, SEEN_PIXELS)?.jpeg(SEEN_QUALITY)?,
            });
        }
        Ok(())
    }

    pub(super) fn view(&mut self, with: &Value) -> Result<Value> {
        let paths = paths_in(with)?;
        let count = paths.len();
        for path in paths {
            self.keep_in_sight(&path)?;
        }
        let warning = (count > MOST_SEEN).then(|| format!("Only {MOST_SEEN} pictures fit."));
        Ok(json!({ "value": "You see them with the report.", "warning": warning }))
    }

    /// Lay sharp pictures of things side by side before the user.
    pub(super) fn display(&mut self, with: &Value) -> Result<Value> {
        let (mut paths, mut captions) = (Vec::new(), Vec::new());
        let things = self.things_in(with)?;
        for (thing, pixels) in self.shots(things)? {
            let path = save(&pixels, "", thing.name(), true)?;
            paths.push(path.to_string_lossy().into_owned());
            captions.push(thing.name().to_string());
        }
        self.show_pictures(&json!({ "paths": paths, "captions": captions }))
    }

    pub(super) fn show_pictures(&mut self, with: &Value) -> Result<Value> {
        let paths = paths_in(with)?;
        if paths.len() > MOST_SHOWN {
            bail!("only {MOST_SHOWN} pictures fit on the screen at once");
        }
        let captions = with["captions"].as_array().map(Vec::as_slice);
        let captions = captions.unwrap_or_default();
        let longest = match paths.len() {
            1 => 2000,
            2..=3 => 1400,
            _ => 900,
        };
        let mut pictures = Vec::new();
        for (at, path) in paths.iter().enumerate() {
            let pixels = Pixels::read(path, longest)?;
            pictures.push(sgt_control_core::stage_shared::Framed {
                jpeg: pixels.jpeg(SHOWN_QUALITY)?,
                size: (pixels.width, pixels.height),
                caption: captions
                    .get(at)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            });
        }
        stage::pictures(&pictures)?;
        let shown = pictures.len();
        value(Ok(format!(
            "{shown} pictures are side by side on the screen of the user."
        )
        .into()))
    }
}

fn is_whole(area: Area, window: &Window) -> bool {
    area.clipped_to(window.area) == area
        || area.width > window.area.width
        || area.height > window.area.height
}

fn paths_in(with: &Value) -> Result<Vec<PathBuf>> {
    let paths = with["paths"].as_array().into_iter().flatten();
    let paths: Vec<PathBuf> = paths.filter_map(Value::as_str).map(PathBuf::from).collect();
    if paths.is_empty() {
        bail!("no picture file was given");
    }
    match paths.iter().find(|path| !path.is_file()) {
        Some(missing) => Err(anyhow!("there is no file {}", missing.display())),
        None => Ok(paths),
    }
}

/// Write a picture to a new file. Nothing that is there already is replaced.
fn save(pixels: &Pixels, wanted: &str, name: &str, many: bool) -> Result<PathBuf> {
    let (folder, stem, ending) = place_for(wanted, name, many)?;
    std::fs::create_dir_all(&folder)
        .with_context(|| format!("the folder {} cannot be made", folder.display()))?;
    let file = match ending.as_str() {
        "png" => pixels.png()?,
        _ => pixels.jpeg(PAPER_QUALITY)?,
    };
    for number in 1..10_000 {
        let name = match number {
            1 => format!("{stem}.{ending}"),
            number => format!("{stem} ({number}).{ending}"),
        };
        let path = folder.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut new) => {
                new.write_all(&file)?;
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(error).with_context(|| format!("{} was not written", path.display()));
            }
        }
    }
    bail!("no free name for {stem:?}")
}

/// The folder, the name without its ending, and the ending.
fn place_for(wanted: &str, name: &str, many: bool) -> Result<(PathBuf, String, String)> {
    let png = "png".to_string();
    if wanted.is_empty() {
        return Ok((own_folder(), file_name(name), png));
    }
    let path = Path::new(wanted);
    let is_folder = path.is_dir() || wanted.ends_with(['\\', '/']);
    let ending = path
        .extension()
        .map(|it| it.to_string_lossy().to_lowercase());
    if is_folder || (many && ending.is_none()) {
        return Ok((path.to_path_buf(), file_name(name), png));
    }
    let folder = path.parent().context("the path has no folder")?;
    let stem = path.file_stem().context("the path has no name")?;
    let stem = stem.to_string_lossy().into_owned();
    match ending.as_deref() {
        None => Ok((folder.to_path_buf(), stem, png)),
        Some(known @ ("png" | "jpg" | "jpeg")) => {
            Ok((folder.to_path_buf(), stem, known.to_string()))
        }
        Some(other) => bail!("a picture is saved as .png or .jpg, not as .{other}"),
    }
}

/// For pictures that nobody gave a place. Those of the day before leave.
fn own_folder() -> PathBuf {
    static TIDY: Once = Once::new();
    let folder = std::env::temp_dir().join(FOLDER);
    TIDY.call_once(|| {
        for file in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let made = file.metadata().and_then(|about| about.modified());
            let is_old = made.is_ok_and(|made| made.elapsed().is_ok_and(|age| age > KEPT_FOR));
            if is_old {
                let _ = std::fs::remove_file(file.path());
            }
        }
    });
    folder
}

/// The words of a name that Windows takes for a file.
fn file_name(name: &str) -> String {
    let allowed = |letter: char| match letter {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
        letter if letter.is_control() => ' ',
        letter => letter,
    };
    let name: String = name.chars().map(allowed).collect();
    let words: Vec<&str> = name.split_whitespace().collect();
    let short: String = words.join(" ").chars().take(MOST_NAME_CHARS).collect();
    let short = short.trim_end_matches(['.', ' ']);
    let device = short.split('.').next().unwrap_or_default().to_uppercase();
    let is_device = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (device.len() == 4 && (device.starts_with("COM") || device.starts_with("LPT")));
    match short {
        "" => "picture".to_string(),
        short if is_device => format!("{short} picture"),
        short => short.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot() -> Pixels {
        Pixels {
            width: 2,
            height: 1,
            rows: vec![1, 2, 3, 0, 4, 5, 6, 0],
        }
    }

    #[test]
    fn a_picture_never_replaces_a_file() {
        let folder = std::env::temp_dir().join(format!("sgt-shots-{}", std::process::id()));
        let wanted = folder.join("new").join("same.png");
        let wanted = wanted.to_string_lossy();
        let first = save(&dot(), &wanted, "a", false).unwrap();
        let before = std::fs::read(&first).unwrap();
        let second = save(&dot(), &wanted, "a", false).unwrap();
        assert!(first.ends_with("same.png") && second.ends_with("same (2).png"));
        assert_eq!(std::fs::read(&first).unwrap(), before);
        let inside = save(&dot(), &folder.to_string_lossy(), "What: a \"name\"?", true).unwrap();
        assert_eq!(inside.parent(), Some(folder.as_path()));
        assert!(inside.ends_with("What a name.png"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_path_says_what_is_meant_by_its_ending() {
        let place = |wanted: &str, many| place_for(wanted, "thing", many);
        let (_, stem, ending) = place("C:\\none here\\shot.JPG", false).unwrap();
        assert_eq!((stem.as_str(), ending.as_str()), ("shot", "jpg"));
        let (folder, stem, _) = place("C:\\none here\\shots", true).unwrap();
        assert!(folder.ends_with("shots") && stem == "thing");
        let (folder, stem, _) = place("C:\\none here\\shots", false).unwrap();
        assert!(folder.ends_with("none here") && stem == "shots");
        assert!(place("C:\\none here\\shot.docx", false).is_err());
    }

    #[test]
    fn any_name_becomes_the_name_of_a_file() {
        assert_eq!(file_name("  a/b:c  "), "a b c");
        assert_eq!(file_name("..."), "picture");
        assert_eq!(file_name("nul"), "nul picture");
        assert_eq!(
            file_name(&"가".repeat(200)).chars().count(),
            MOST_NAME_CHARS
        );
    }
}
