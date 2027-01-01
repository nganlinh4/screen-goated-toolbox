//! Puts the engine together from the files of a pack.

use super::{core_strengths, litert::Graph, opencl::Chip, pace::Pace, sit, sound, thread_id};
use crate::{
    phone::{
        codes::Codes,
        composer,
        cores::Seats,
        matrix, meaning,
        tables::{Reading, Tables},
        team::Team,
        waves::Waves,
    },
    score::{Step, Style},
};
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::mpsc,
};

/// Everything the music needs on this phone.
pub struct Stage {
    libraries: PathBuf,
    models: PathBuf,
    seats: Seats,
    chip: Chip,
}

impl Stage {
    /// Takes the folder of the pack.
    pub fn from_arguments(arguments: Vec<OsString>) -> Result<Self> {
        let [folder] = <[_; 1]>::try_from(arguments)
            .ok()
            .context("the music engine needs the folder of its pack")?;
        Self::at(Path::new(&folder))
    }

    /// Finds out quickly whether this phone can play, before the large files are read.
    pub(super) fn at(folder: &Path) -> Result<Self> {
        ensure!(
            matrix::is_fast(),
            "this phone's processor has no 8-bit matrix instructions (i8mm)"
        );
        ensure!(folder.is_absolute(), "{} is no folder", folder.display());
        Ok(Self {
            libraries: folder.join("lib/arm64-v8a"),
            models: folder.join("models/mrt2-small-phone"),
            seats: Seats::among(&core_strengths()),
            chip: Chip::open()?,
        })
    }

    pub(crate) fn composer(&self) -> Result<Composer> {
        let (team, pace) = team(&self.seats.composer, composer::CORES)?;
        let tables = Tables::open(&self.models.join("music.safetensors"), Reading::Now)?;
        Ok(Composer {
            writer: composer::Composer::load(&tables, team)?,
            pace,
        })
    }

    pub(super) fn composing_cores(&self) -> &[usize] {
        &self.seats.composer
    }

    pub(crate) fn sound(&self) -> Result<sound::Sound> {
        let tables = Tables::open(&self.models.join("sound.safetensors"), Reading::WhenNeeded)?;
        let window = tables.sized("window", sound::WINDOW)?;
        let model = self.models.join("sound.tflite");
        let graph = Graph::load(&self.libraries, &model, &self.chip)?;
        let (_, pace) = team(&self.seats.sound, 1)?;
        Ok(sound::Sound::new(
            graph,
            Codes::load(&tables)?,
            Waves::new(window),
            pace,
        ))
    }

    pub(crate) fn meaning(&self) -> Result<Meaning> {
        let tables = Tables::open(&self.models.join("words.safetensors"), Reading::WhenNeeded)?;
        let cores = self.seats.reader.clone();
        let (team, _) = team(&cores, READERS)?;
        Ok(Meaning {
            models: meaning::Meaning::load(&tables, team)?,
            cores,
        })
    }

    pub(crate) fn vocabulary(&self) -> PathBuf {
        self.models.join("vocabulary.json")
    }

    pub(crate) fn takes_turns(&self) -> bool {
        false
    }

    pub(crate) fn describe(&self) -> String {
        let order = if self.chip.gives_way {
            "after"
        } else {
            "beside"
        };
        format!("{:?}, graphics {order} the picture", self.seats)
    }
}

/// Cores that read words beside the music.
const READERS: usize = 2;

/// A team with one helper on each of `cores` except the first, where the leader sits. If
/// the system chooses the cores, the team gets `size` members.
pub(super) fn team(cores: &[usize], size: usize) -> Result<(Team, Pace)> {
    let helpers = if cores.is_empty() {
        size
    } else {
        size.min(cores.len())
    } - 1;
    let seats = cores.to_vec();
    let (arrived, arrivals) = mpsc::channel();
    let team = Team::new(helpers, move |number| {
        sit(seats
            .get(number + 1..)
            .and_then(|rest| rest.get(..1))
            .unwrap_or_default());
        let _ = arrived.send(thread_id());
    })?;
    Ok((team, Pace::new(cores, arrivals, helpers)))
}

pub(crate) struct Composer {
    writer: composer::Composer,
    pace: Pace,
}

impl Composer {
    pub(crate) fn start_over(&mut self) -> Result<()> {
        self.pace.settle();
        self.writer.start_over();
        Ok(())
    }

    pub(crate) fn follow(&mut self, style: &Style, drums: bool) -> Result<()> {
        self.writer.follow(style, drums)
    }

    pub(crate) fn step(&mut self) -> Result<Step> {
        self.pace.step(|| self.writer.step())
    }
}

/// The words, read on the small cores.
pub(crate) struct Meaning {
    models: meaning::Meaning,
    cores: Vec<usize>,
}

impl Meaning {
    pub(crate) fn read(&mut self, pieces: &[i32]) -> Result<Vec<f32>> {
        sit(&self.cores);
        self.models.read(pieces)
    }

    pub(crate) fn map(&mut self, meaning: &[f32]) -> Result<Vec<f32>> {
        sit(&self.cores);
        Ok(self.models.map(meaning))
    }

    pub(crate) fn name(&mut self, sound: &[f32]) -> Result<Style> {
        Ok(self.models.name(sound))
    }
}
