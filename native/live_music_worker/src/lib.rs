//! Makes endless music for a host, on a PC or on a phone.

mod band;
mod chance;
#[cfg(windows)]
mod pc;
// The phone's own code for the models also runs on a PC, slowly, so its tests do too.
#[cfg(any(target_os = "android", test))]
mod phone;
mod samples;
mod score;
mod style;
mod words;

#[cfg(windows)]
use pc as player;
#[cfg(target_os = "android")]
use phone as player;

use anyhow::Result;
pub use player::Stage;
use sgt_live_music_protocol::{self as protocol, Event};
use std::{
    io::{BufReader, Read, Write},
    sync::{Arc, Mutex, PoisonError, mpsc},
};

type Host = Arc<Mutex<Box<dyn Write + Send>>>;

/// Follows the commands of the host until the host is gone. A failure ends the process.
pub fn perform(
    stage: impl FnOnce() -> Result<Stage>,
    commands: impl Read + Send + 'static,
    events: impl Write + Send + 'static,
) {
    let host: Host = Arc::new(Mutex::new(Box::new(events)));
    if let Err(error) = play(stage, commands, &host) {
        give_up(&host, &error);
    }
}

fn play(
    stage: impl FnOnce() -> Result<Stage>,
    commands: impl Read + Send + 'static,
    host: &Host,
) -> Result<()> {
    let stage = stage()?;
    let (listener, failing) = (Arc::clone(host), Arc::clone(host));
    let mut band = band::Band::gather(
        &stage,
        move |take, sound| tell(&listener, &Event::Music { take, sound }),
        move |error| give_up(&failing, &error),
    )?;
    let block_ms = band.rehearse()?;
    player::log(&format!(
        "ready block_ms={block_ms:.1} {}",
        stage.describe()
    ));
    tell(host, &Event::Ready { block_ms })?;

    let (wanted, waiting) = mpsc::channel();
    let ears = Arc::clone(host);
    std::thread::Builder::new()
        .name("commands".into())
        .spawn(move || {
            let mut reader = BufReader::new(commands);
            loop {
                match protocol::read_command(&mut reader) {
                    Ok(Some(command)) => {
                        if wanted.send(command).is_err() {
                            return;
                        }
                    }
                    Ok(None) => return player::host_left(),
                    Err(error) => give_up(&ears, &error.into()),
                }
            }
        })?;
    band.play(&waiting)
}

fn tell(host: &Host, event: &Event) -> Result<()> {
    let mut out = host.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(protocol::write_event(&mut out.as_mut(), event)?)
}

/// A failed engine cannot be used again, so the host starts a new worker.
fn give_up(host: &Host, error: &anyhow::Error) -> ! {
    let message = format!("{error:#}");
    player::log(&message);
    let _ = tell(host, &Event::Failed { message });
    player::leave(1)
}
