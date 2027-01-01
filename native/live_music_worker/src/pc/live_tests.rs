//! Plays real music with the packaged models. Ignored, because they are not in the
//! repository. `SGT_MUSIC_RUNTIME` and `SGT_MUSIC_MODELS` name the folders,
//! `SGT_MUSIC_SEATS` may hold "composer,sound,turns", `SGT_MUSIC_STYLES` two styles with a
//! comma between them, `SGT_MUSIC_NO_DRUMS` leaves the drums out, and `SGT_MUSIC_WAV`
//! keeps the music.

use super::*;
use crate::band::Band;
use sgt_live_music_protocol::{BLOCK_MS, CHANNELS, Command, Prompt, SAMPLE_RATE};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetProcessTimes},
};

const BLOCKS: u32 = 60;

fn folder(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")))
}

fn stage() -> Stage {
    let runtime = folder("SGT_MUSIC_RUNTIME");
    let mut stage = Stage::set(&runtime, &folder("SGT_MUSIC_MODELS")).unwrap();
    if let Ok(text) = std::env::var("SGT_MUSIC_SEATS") {
        let numbers: Vec<usize> = text.split(',').map(|part| part.parse().unwrap()).collect();
        stage.seats = Seats {
            composer: numbers[0],
            sound: numbers[1],
            take_turns: numbers[2] != 0,
        };
    }
    stage
}

fn processor_time() -> Duration {
    let mut times = [FILETIME::default(); 4];
    let [created, ended, kernel, user] = &mut times;
    // SAFETY: All four results are valid for the call.
    unsafe { GetProcessTimes(GetCurrentProcess(), created, ended, kernel, user) }.unwrap();
    let ticks =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(times[2]) + ticks(times[3])) * 100)
}

fn prompts(text: &str) -> Vec<Prompt> {
    vec![Prompt {
        text: text.into(),
        weight: 1.0,
    }]
}

#[test]
#[ignore = "needs the packaged models"]
fn music_is_ready_before_it_plays() {
    let started = Instant::now();
    let stage = stage();
    let (blocks, heard) = mpsc::channel();
    let mut band = Band::gather(
        &stage,
        move |take, block| Ok(blocks.send((Instant::now(), take, block))?),
        |error| panic!("{error:#}"),
    )
    .unwrap();
    let loaded = started.elapsed();
    let rehearsed = band.rehearse().unwrap();
    let ready = started.elapsed();

    let styles = std::env::var("SGT_MUSIC_STYLES").unwrap_or("Bossa Nova,Drum and Bass".into());
    let (first, second) = styles.split_once(',').unwrap();
    let drums = std::env::var_os("SGT_MUSIC_NO_DRUMS").is_none();
    let (take, blocks) = (4, BLOCKS / 2);
    let (commands, waiting) = mpsc::channel();
    let play = Command::Play {
        take,
        prompts: prompts(first),
        drums,
        blocks,
    };
    commands.send(play).unwrap();
    let (first, second) = (first.to_owned(), second.to_owned());
    let (began, work) = (Instant::now(), processor_time());
    let conductor = std::thread::spawn(move || {
        let half: Vec<_> = (0..blocks).map(|_| heard.recv().unwrap()).collect();
        commands.send(Command::More { take: 9, blocks: 9 }).unwrap();
        commands.send(Command::More { take, blocks }).unwrap();
        // A hand that drags through all of the second half, and a new word now and then.
        let rest = (0..blocks).map(|block| {
            for turn in 1..=2 {
                let mut prompts = prompts(&second);
                prompts.push(Prompt {
                    text: format!("{first} {}", block / 10),
                    weight: (block * 2 + turn) as f32 / 200.0,
                });
                commands
                    .send(Command::Steer {
                        take,
                        prompts,
                        drums,
                    })
                    .unwrap();
            }
            heard.recv().unwrap()
        });
        let all: Vec<_> = half.into_iter().chain(rest).collect();
        commands.send(Command::Stop).unwrap();
        drop(commands);
        all
    });
    band.play(&waiting).unwrap();
    let music = conductor.join().unwrap();
    let (took, work) = (began.elapsed(), processor_time() - work);

    assert_eq!(music.len(), BLOCKS as usize);
    assert!(music.iter().all(|(_, heard, _)| *heard == take));
    let mut waits: Vec<f32> = music
        .windows(2)
        .map(|pair| (pair[1].0 - pair[0].0).as_secs_f32() * 1_000.0)
        .collect();
    let mean = |waits: &[f32]| waits.iter().sum::<f32>() / waits.len() as f32;
    let (calm, dragging) = waits.split_at(waits.len() / 2);
    let (calm, dragging) = (mean(calm), mean(dragging));
    waits.sort_by(f32::total_cmp);
    let sound: Vec<u8> = music.into_iter().flat_map(|(_, _, block)| block).collect();
    let loud = loudness(&sound);
    let plays = (BLOCKS * BLOCK_MS) as f32;
    println!(
        "{} loaded {:.1}s ready {:.1}s | block p50 {:.1} p95 {:.1} worst {:.1} of \
         {BLOCK_MS} ms, rehearsal said {rehearsed:.1} | {:.0} % of the time, {:.1} cores while \
         playing live | a block takes {calm:.1}, while dragging {dragging:.1} | loudness {loud:.3}",
        stage.describe(),
        loaded.as_secs_f32(),
        ready.as_secs_f32(),
        waits[waits.len() / 2],
        waits[waits.len() * 95 / 100],
        waits[waits.len() - 1],
        took.as_secs_f32() * 100_000.0 / plays,
        work.as_secs_f32() * 1_000.0 / plays,
    );
    assert!(loud > 0.005, "the music is silent");
    assert!(dragging < calm * 1.5, "changing the mix holds the music up");
    if let Some(path) = std::env::var_os("SGT_MUSIC_WAV") {
        std::fs::write(path, wav(&sound)).unwrap();
    }
}

fn loudness(sound: &[u8]) -> f32 {
    let samples = sound
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| f32::from(i16::from_le_bytes(pair)) / 32_768.0);
    let count = samples.len() as f32;
    (samples.map(|sample| sample * sample).sum::<f32>() / count).sqrt()
}

fn wav(sound: &[u8]) -> Vec<u8> {
    let frame = (CHANNELS * 2) as u32;
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + sound.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend((CHANNELS as u16).to_le_bytes());
    file.extend(SAMPLE_RATE.to_le_bytes());
    file.extend((SAMPLE_RATE * frame).to_le_bytes());
    file.extend((frame as u16).to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend((sound.len() as u32).to_le_bytes());
    file.extend(sound);
    file
}
