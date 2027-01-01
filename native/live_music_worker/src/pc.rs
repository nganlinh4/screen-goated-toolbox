//! Plays the models on a PC.

mod composer;
mod engine;
mod meaning;
mod power;
mod sound;

pub(crate) use self::{composer::Composer, meaning::Meaning, sound::Sound};
use anyhow::{Context, Result, bail};
use engine::Engine;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Steps of music that wait to become sound.
pub(crate) const WAITING: usize = 2;

/// Everything the music needs on this PC.
pub struct Stage {
    engine: Engine,
    models: PathBuf,
    seats: Seats,
}

impl Stage {
    /// Takes `--runtime <folder> --models <folder>`.
    pub fn from_arguments(arguments: Vec<OsString>) -> Result<Self> {
        let folders = Folders::from_arguments(arguments)?;
        Self::set(&folders.runtime, &folders.models)
    }

    fn set(runtime: &Path, models: &Path) -> Result<Self> {
        power::stay_fast();
        let engine = Engine::start(runtime)?;
        let seats = Seats::for_this_pc(&engine);
        let models = models.to_path_buf();
        Ok(Self {
            engine,
            models,
            seats,
        })
    }

    pub(crate) fn composer(&self) -> Result<Composer> {
        Composer::load(&self.engine, &self.models, self.seats.composer)
    }

    pub(crate) fn sound(&self) -> Result<Sound> {
        Sound::load(&self.engine, &self.models, self.seats.sound)
    }

    pub(crate) fn meaning(&self) -> Result<Meaning> {
        Meaning::load(&self.engine, &self.models)
    }

    pub(crate) fn vocabulary(&self) -> PathBuf {
        self.models.join("vocabulary.json")
    }

    pub(crate) fn takes_turns(&self) -> bool {
        self.seats.take_turns
    }

    pub(crate) fn describe(&self) -> String {
        format!("{:?}", self.seats)
    }
}

pub(crate) fn log(message: &str) {
    eprintln!("[LiveMusic] {message}");
}

/// Nobody is left to hear the rest, so the process ends at once.
pub(crate) fn host_left() {
    leave(0)
}

pub(crate) fn leave(code: i32) -> ! {
    std::process::exit(code)
}

struct Folders {
    runtime: PathBuf,
    models: PathBuf,
}

impl Folders {
    fn from_arguments(arguments: Vec<OsString>) -> Result<Self> {
        let [runtime_flag, runtime, models_flag, models] = <[_; 4]>::try_from(arguments)
            .ok()
            .context("the worker needs --runtime and --models")?;
        if runtime_flag != "--runtime" || models_flag != "--models" {
            bail!("the worker needs --runtime and --models");
        }
        let folder = |given: OsString| {
            let path = PathBuf::from(given);
            if !path.is_absolute() || !path.is_dir() {
                bail!("{} is not a folder", path.display());
            }
            Ok(path)
        };
        Ok(Self {
            runtime: folder(runtime)?,
            models: folder(models)?,
        })
    }
}

/// How the processor's cores are shared out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seats {
    composer: usize,
    sound: usize,
    take_turns: bool,
}

impl Seats {
    fn for_this_pc(engine: &Engine) -> Self {
        if !engine.is_processor() {
            return Self {
                composer: 1,
                sound: 1,
                take_turns: true,
            };
        }
        Self::on_cores(power::cores())
    }

    /// More cores than these make the music ready sooner than anybody needs it, and take
    /// them away from everything else the listener does.
    fn on_cores(cores: usize) -> Self {
        match cores {
            0..=3 => Self {
                composer: cores.max(1),
                sound: cores.max(1),
                take_turns: true,
            },
            4 | 5 => Self {
                composer: 2,
                sound: 2,
                take_turns: false,
            },
            _ => Self {
                composer: 3,
                sound: 3,
                take_turns: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_real_folders_are_taken() {
        let here = std::env::current_dir().unwrap().into_os_string();
        let arguments = |runtime: &std::ffi::OsStr| {
            vec![
                "--runtime".into(),
                runtime.to_owned(),
                "--models".into(),
                here.clone(),
            ]
        };
        assert!(Folders::from_arguments(arguments(&here)).is_ok());
        assert!(Folders::from_arguments(arguments("src".as_ref())).is_err());
        assert!(Folders::from_arguments(vec![here]).is_err());
    }

    #[test]
    fn small_processors_take_turns_and_large_ones_keep_cores_for_others() {
        for (cores, composer, sound, take_turns) in [
            (0, 1, 1, true),
            (2, 2, 2, true),
            (4, 2, 2, false),
            (6, 3, 3, false),
            (32, 3, 3, false),
        ] {
            let expected = Seats {
                composer,
                sound,
                take_turns,
            };
            assert_eq!(Seats::on_cores(cores), expected, "{cores} cores");
        }
    }
}

#[cfg(test)]
mod live_tests;
