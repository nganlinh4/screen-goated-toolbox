//! Messages between the desktop host and the live music worker.
//!
//! The host asks for music in blocks and gets each block as sound. Asking is what paces
//! the worker: it never runs further ahead than the listener wants, and it stops working
//! when nobody asks. A *take* is one press of Play. Sound of an older take can still be
//! on its way when a new one starts, so every block names its take.

use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

/// Declared by every delivery of the worker and checked before one is selected.
pub const PROTOCOL: &str = "sgtm-v1";

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// The music model makes sound in steps of this many samples per channel.
pub const STEP_SAMPLES: usize = 1_920;
pub const STEPS_PER_BLOCK: usize = 4;
pub const BLOCK_BYTES: usize = STEP_SAMPLES * STEPS_PER_BLOCK * CHANNELS * size_of::<i16>();
/// How long one block plays.
pub const BLOCK_MS: u32 = (STEP_SAMPLES * STEPS_PER_BLOCK) as u32 * 1_000 / SAMPLE_RATE;

pub const MAX_PROMPTS: usize = 32;
pub const MAX_PROMPT_CHARS: usize = 400;
/// More blocks than any listener keeps in reserve.
pub const MAX_BLOCKS_AHEAD: u32 = 256;
const MAX_COMMAND_BYTES: usize = 256 * 1024;
const MAX_TEXT_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Prompt {
    pub text: String,
    pub weight: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// Starts new music, with this many blocks wanted at once.
    Play {
        take: u32,
        prompts: Vec<Prompt>,
        drums: bool,
        blocks: u32,
    },
    /// Steers the music that is playing.
    Steer {
        take: u32,
        prompts: Vec<Prompt>,
        drums: bool,
    },
    /// Asks for more blocks.
    More {
        take: u32,
        blocks: u32,
    },
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The worker can play. Making one block takes it this long.
    Ready { block_ms: f32 },
    /// Left and right samples in turns, `BLOCK_BYTES` long.
    Music { take: u32, sound: Vec<u8> },
    /// The worker cannot go on.
    Failed { message: String },
}

const READY: u8 = 1;
const MUSIC: u8 = 2;
const FAILED: u8 = 3;

pub fn write_command(writer: &mut impl Write, command: &Command) -> io::Result<()> {
    check(command)?;
    let body = serde_json::to_vec(command)?;
    if body.len() > MAX_COMMAND_BYTES {
        return Err(invalid("live music command is too long"));
    }
    writer.write_all(&(body.len() as u32).to_le_bytes())?;
    writer.write_all(&body)?;
    writer.flush()
}

/// The next command, or nothing once the host has closed its end.
pub fn read_command(reader: &mut impl Read) -> io::Result<Option<Command>> {
    let mut length = [0_u8; 4];
    match reader.read_exact(&mut length) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        result => result?,
    }
    let body = read_body(reader, u32::from_le_bytes(length), MAX_COMMAND_BYTES)?;
    let command = serde_json::from_slice(&body)?;
    check(&command)?;
    Ok(Some(command))
}

pub fn write_event(writer: &mut impl Write, event: &Event) -> io::Result<()> {
    let (kind, take, body) = match event {
        Event::Ready { block_ms } => (READY, 0, &block_ms.to_le_bytes()[..]),
        Event::Music { take, sound } => {
            if sound.len() != BLOCK_BYTES {
                return Err(invalid("live music block has the wrong length"));
            }
            (MUSIC, *take, sound.as_slice())
        }
        Event::Failed { message } => {
            let end = message.floor_char_boundary(MAX_TEXT_BYTES);
            (FAILED, 0, &message.as_bytes()[..end])
        }
    };
    writer.write_all(&[kind])?;
    writer.write_all(&take.to_le_bytes())?;
    writer.write_all(&(body.len() as u32).to_le_bytes())?;
    writer.write_all(body)?;
    writer.flush()
}

pub fn read_event(reader: &mut impl Read) -> io::Result<Event> {
    let mut head = [0_u8; 9];
    reader.read_exact(&mut head)?;
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (take, length) = (word(1), word(5));
    match head[0] {
        READY => {
            let body = read_body(reader, length, 4)?;
            let bytes = body.try_into().map_err(|_| invalid("unreadable speed"))?;
            Ok(Event::Ready {
                block_ms: f32::from_le_bytes(bytes),
            })
        }
        MUSIC => {
            let sound = read_body(reader, length, BLOCK_BYTES)?;
            if sound.len() != BLOCK_BYTES {
                return Err(invalid("live music block has the wrong length"));
            }
            Ok(Event::Music { take, sound })
        }
        FAILED => Ok(Event::Failed {
            message: String::from_utf8_lossy(&read_body(reader, length, MAX_TEXT_BYTES)?).into(),
        }),
        _ => Err(invalid("unknown live music event")),
    }
}

fn check(command: &Command) -> io::Result<()> {
    let (prompts, blocks) = match command {
        Command::Play {
            prompts, blocks, ..
        } => (prompts.as_slice(), *blocks),
        Command::Steer { prompts, .. } => (prompts.as_slice(), 0),
        Command::More { blocks, .. } => return in_range(*blocks),
        Command::Stop => return Ok(()),
    };
    let readable = |prompt: &Prompt| {
        prompt.weight.is_finite()
            && prompt.weight > 0.0
            && !prompt.text.trim().is_empty()
            && prompt.text.chars().count() <= MAX_PROMPT_CHARS
    };
    if prompts.is_empty() || prompts.len() > MAX_PROMPTS || !prompts.iter().all(readable) {
        return Err(invalid("live music prompts are not usable"));
    }
    in_range(blocks)
}

fn in_range(blocks: u32) -> io::Result<()> {
    if blocks > MAX_BLOCKS_AHEAD {
        return Err(invalid("too much music was asked for"));
    }
    Ok(())
}

fn read_body(reader: &mut impl Read, length: u32, limit: usize) -> io::Result<Vec<u8>> {
    let length = length as usize;
    if length > limit {
        return Err(invalid("live music message is too long"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(body)
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompts(text: &str, weight: f32) -> Vec<Prompt> {
        vec![Prompt {
            text: text.into(),
            weight,
        }]
    }

    #[test]
    fn commands_arrive_as_they_were_sent() {
        let commands = [
            Command::Play {
                take: 3,
                prompts: prompts("Bossa Nova", 0.5),
                drums: true,
                blocks: 12,
            },
            Command::Steer {
                take: 3,
                prompts: prompts("Nhạc vàng", 2.0),
                drums: false,
            },
            Command::More { take: 3, blocks: 1 },
            Command::Stop,
        ];
        let mut wire = Vec::new();
        for command in &commands {
            write_command(&mut wire, command).unwrap();
        }
        let mut reader = wire.as_slice();
        for command in commands {
            assert_eq!(read_command(&mut reader).unwrap(), Some(command));
        }
        assert_eq!(read_command(&mut reader).unwrap(), None);
    }

    #[test]
    fn events_arrive_as_they_were_sent() {
        let events = [
            Event::Ready { block_ms: 76.5 },
            Event::Music {
                take: 9,
                sound: vec![7; BLOCK_BYTES],
            },
            Event::Failed {
                message: "no memory".into(),
            },
        ];
        let mut wire = Vec::new();
        for event in &events {
            write_event(&mut wire, event).unwrap();
        }
        let mut reader = wire.as_slice();
        for event in events {
            assert_eq!(read_event(&mut reader).unwrap(), event);
        }
        assert!(read_event(&mut reader).is_err());
    }

    #[test]
    fn unusable_prompts_and_sizes_are_refused() {
        for prompts in [
            Vec::new(),
            prompts("  ", 1.0),
            prompts("Funk", 0.0),
            prompts("Funk", f32::NAN),
            prompts(&"x".repeat(MAX_PROMPT_CHARS + 1), 1.0),
        ] {
            let command = Command::Steer {
                take: 1,
                prompts,
                drums: true,
            };
            assert!(write_command(&mut Vec::new(), &command).is_err());
        }
        let blocks = MAX_BLOCKS_AHEAD + 1;
        assert!(write_command(&mut Vec::new(), &Command::More { take: 1, blocks }).is_err());
        assert!(read_command(&mut &u32::MAX.to_le_bytes()[..]).is_err());
        let mut long = vec![MUSIC, 0, 0, 0, 0];
        long.extend(u32::MAX.to_le_bytes());
        assert!(read_event(&mut long.as_slice()).is_err());
    }

    #[test]
    fn a_block_is_160_milliseconds() {
        assert_eq!(BLOCK_MS, 160);
    }
}
