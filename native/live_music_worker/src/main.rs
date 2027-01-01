//! Makes endless music on this PC for the desktop host.

mod band;
mod chance;
mod composer;
mod engine;
mod power;
mod sound;
mod style;
mod words;

use anyhow::{Context, Result, bail};
use sgt_live_music_protocol::{self as protocol, Event};
use std::{
    io::{BufReader, Stdout, Write as _},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, mpsc},
};

type Host = Arc<Mutex<Stdout>>;

fn main() {
    let host = Host::new(Mutex::new(std::io::stdout()));
    if let Err(error) = run(&host) {
        give_up(&host, &error);
    }
}

fn run(host: &Host) -> Result<()> {
    let folders = Folders::from_arguments(std::env::args_os().skip(1).collect())?;
    power::stay_fast();
    let engine = engine::Engine::start(&folders.runtime)?;
    let seats = band::Seats::for_this_pc(&engine);
    let (listener, stage) = (Arc::clone(host), Arc::clone(host));
    let mut band = band::Band::gather(
        &engine,
        &folders.models,
        seats,
        move |take, sound| tell(&listener, &Event::Music { take, sound }),
        move |error| give_up(&stage, &error),
    )?;
    let block_ms = band.rehearse()?;
    eprintln!("[LiveMusic] ready block_ms={block_ms:.1} {seats:?}");
    tell(host, &Event::Ready { block_ms })?;

    let (commands, waiting) = mpsc::channel();
    let ears = Arc::clone(host);
    std::thread::Builder::new()
        .name("commands".into())
        .spawn(move || {
            let mut reader = BufReader::new(std::io::stdin());
            loop {
                match protocol::read_command(&mut reader) {
                    Ok(Some(command)) => {
                        if commands.send(command).is_err() {
                            return;
                        }
                    }
                    // The host is gone, and nobody is left to hear the rest.
                    Ok(None) => std::process::exit(0),
                    Err(error) => give_up(&ears, &error.into()),
                }
            }
        })?;
    band.play(&waiting)
}

fn tell(host: &Host, event: &Event) -> Result<()> {
    let mut out = host.lock().unwrap_or_else(PoisonError::into_inner);
    protocol::write_event(&mut *out, event)?;
    Ok(out.flush()?)
}

/// A failed engine cannot be used again, so the host starts a new worker.
fn give_up(host: &Host, error: &anyhow::Error) -> ! {
    let message = format!("{error:#}");
    eprintln!("[LiveMusic] {message}");
    let _ = tell(host, &Event::Failed { message });
    std::process::exit(1)
}

struct Folders {
    runtime: PathBuf,
    models: PathBuf,
}

impl Folders {
    fn from_arguments(arguments: Vec<std::ffi::OsString>) -> Result<Self> {
        let [runtime_flag, runtime, models_flag, models] = <[_; 4]>::try_from(arguments)
            .ok()
            .context("the worker needs --runtime and --models")?;
        if runtime_flag != "--runtime" || models_flag != "--models" {
            bail!("the worker needs --runtime and --models");
        }
        let folder = |given: std::ffi::OsString| {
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
}
