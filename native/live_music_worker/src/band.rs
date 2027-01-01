//! Plays what the listener asks for.
//!
//! Composing and making sound run beside each other, each a little ahead of the other, so
//! a processor uses its cores better. Where they would only get into each other's way, on
//! a graphics card or a small processor, they take turns instead.

use crate::{
    composer::{Composer, Step},
    engine::Engine,
    sound::Sound,
    style::{Answer, Reader, Stylist},
};
use anyhow::{Context, Result, anyhow, bail};
use sgt_live_music_protocol::{Command, Prompt, STEPS_PER_BLOCK};
use std::{
    path::Path,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, SyncSender},
    },
    time::Instant,
};

/// Steps of music that wait to become sound.
const WAITING: usize = 2;
/// The first steps are slow, because both engines still prepare.
const WARM_UP: usize = 6;
const REHEARSED: usize = 12;

/// How the processor's cores are shared out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seats {
    pub composer: usize,
    pub sound: usize,
    pub take_turns: bool,
}

impl Seats {
    pub(crate) fn for_this_pc(engine: &Engine) -> Self {
        if !engine.is_processor() {
            return Self {
                composer: 1,
                sound: 1,
                take_turns: true,
            };
        }
        Self::on_cores(crate::power::cores())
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

enum Job {
    /// New music. Without a take nobody hears it.
    Start(Option<u32>),
    Step(Step),
    /// Answers once everything before it is done.
    Caught(SyncSender<()>),
}

type Turn = Option<Arc<Mutex<()>>>;

pub(crate) struct Band {
    composer: Composer,
    stylist: Stylist,
    sound: SyncSender<Job>,
    turn: Turn,
}

impl Band {
    /// `hear` gets every finished block and its take, `fail` the reason why none follow.
    pub(crate) fn gather(
        engine: &Engine,
        models: &Path,
        seats: Seats,
        mut hear: impl FnMut(u32, Vec<u8>) -> Result<()> + Send + 'static,
        fail: impl FnOnce(anyhow::Error) + Send + 'static,
    ) -> Result<Self> {
        let (composer, reader, mut sound) = std::thread::scope(|scope| -> Result<_> {
            let reader = scope.spawn(|| Reader::load(engine, models));
            let sound = scope.spawn(|| Sound::load(engine, models, seats.sound));
            let composer = Composer::load(engine, models, seats.composer)?;
            let crashed = |_| anyhow!("loading the music models crashed");
            Ok((
                composer,
                reader.join().map_err(crashed)??,
                sound.join().map_err(crashed)??,
            ))
        })?;
        let turn: Turn = seats.take_turns.then(Arc::default);
        let (jobs, todo) = mpsc::sync_channel(WAITING);
        let sound_turn = turn.clone();
        std::thread::Builder::new()
            .name("sound".into())
            .spawn(move || {
                if let Err(error) = make_sound(&mut sound, &todo, &sound_turn, &mut hear) {
                    fail(error);
                }
            })?;
        Ok(Self {
            composer,
            stylist: Stylist::hire(reader)?,
            sound: jobs,
            turn,
        })
    }

    /// Plays to nobody and returns how many milliseconds one block takes.
    pub(crate) fn rehearse(&mut self) -> Result<f32> {
        let prompt = Prompt {
            text: "music".into(),
            weight: 1.0,
        };
        self.start(None, vec![prompt], true)?;
        for _ in 0..WARM_UP {
            self.step()?;
        }
        self.catch_up()?;
        let started = Instant::now();
        for _ in 0..REHEARSED {
            self.step()?;
        }
        self.catch_up()?;
        let step = started.elapsed().as_secs_f32() * 1_000.0 / REHEARSED as f32;
        Ok(step * STEPS_PER_BLOCK as f32)
    }

    /// Follows the commands until the host stops sending any.
    pub(crate) fn play(&mut self, commands: &Receiver<Command>) -> Result<()> {
        let mut now: Option<(u32, u32)> = None;
        loop {
            let waiting = if matches!(now, Some((_, 1..))) {
                commands.try_recv().ok()
            } else {
                match commands.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return Ok(()),
                }
            };
            if let Some(command) = waiting {
                now = self.obey(command, now)?;
                continue;
            }
            for _ in 0..STEPS_PER_BLOCK {
                self.step()?;
            }
            if let Some((_, due)) = &mut now {
                *due -= 1;
            }
        }
    }

    /// Returns the take that plays from now on and how many blocks of it are wanted.
    fn obey(&mut self, command: Command, now: Option<(u32, u32)>) -> Result<Option<(u32, u32)>> {
        Ok(match command {
            Command::Play {
                take,
                prompts,
                drums,
                blocks,
            } => {
                self.start(Some(take), prompts, drums)?;
                Some((take, blocks))
            }
            Command::Steer {
                take,
                prompts,
                drums,
            } => {
                if now.is_some_and(|(playing, _)| playing == take) {
                    self.stylist.ask(prompts, drums)?;
                }
                now
            }
            Command::More { take, blocks } => match now {
                Some((playing, due)) if playing == take => Some((take, due.saturating_add(blocks))),
                other => other,
            },
            Command::Stop => None,
        })
    }

    fn start(&mut self, take: Option<u32>, prompts: Vec<Prompt>, drums: bool) -> Result<()> {
        self.stylist.ask(prompts, drums)?;
        let answer = self.stylist.wait()?;
        self.follow(&answer)?;
        self.composer.start_over()?;
        self.send(Job::Start(take))
    }

    fn follow(&mut self, answer: &Answer) -> Result<()> {
        self.composer.follow(&answer.style, answer.drums)
    }

    fn step(&mut self) -> Result<()> {
        if let Some(answer) = self.stylist.news()? {
            self.follow(&answer)?;
        }
        let tokens = in_turn(&self.turn, || self.composer.step())?;
        self.send(Job::Step(tokens))
    }

    fn catch_up(&self) -> Result<()> {
        let (caught, done) = mpsc::sync_channel(1);
        self.send(Job::Caught(caught))?;
        done.recv().context("the sound decoder stopped")
    }

    fn send(&self, job: Job) -> Result<()> {
        if self.sound.send(job).is_err() {
            bail!("the sound decoder stopped");
        }
        Ok(())
    }
}

fn make_sound(
    sound: &mut Sound,
    todo: &Receiver<Job>,
    turn: &Turn,
    hear: &mut impl FnMut(u32, Vec<u8>) -> Result<()>,
) -> Result<()> {
    let mut take = None;
    while let Ok(job) = todo.recv() {
        match job {
            Job::Start(next) => {
                take = next;
                sound.start_over()?;
            }
            Job::Step(tokens) => {
                let block = in_turn(turn, || sound.add(&tokens))?;
                if let (Some(block), Some(take)) = (block, take) {
                    hear(take, block)?;
                }
            }
            Job::Caught(answer) => {
                let _ = answer.send(());
            }
        }
    }
    Ok(())
}

fn in_turn<T>(turn: &Turn, work: impl FnOnce() -> T) -> T {
    let _turn = turn
        .as_ref()
        .map(|turn| turn.lock().unwrap_or_else(PoisonError::into_inner));
    work()
}

#[cfg(test)]
mod tests {
    use super::*;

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
#[path = "band_live_tests.rs"]
mod live_tests;
