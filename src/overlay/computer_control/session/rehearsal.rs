//! Runs a whole session against the real model, screen and orb.
//!
//! `CONTROL_SCRIPT` may also be `follow:<file>`: lines added to that file are
//! carried out as they come, until one says `quit`.
//!
//! ```text
//! # Set CONTROL_ONLY and CONTROL_SCRIPT for an isolated test before running.
//! cargo test --bin screen-goated-toolbox control_rehearsal -- --ignored --nocapture
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::ear::Microphone;
use super::{run_with, submit_typed};
use crate::overlay::computer_control::diary::note;
use crate::overlay::computer_control::orb;
use crate::win_raii::lock_unpoisoned;

/// Writes what the model and the page get, to try both outside the app.
#[test]
#[ignore = "writes files for experiments"]
fn control_dump() {
    let folder = std::path::PathBuf::from(std::env::var("CONTROL_DUMP").unwrap());
    let setup = super::wire::setup("Aoede", None);
    std::fs::write(folder.join("setup.json"), setup.to_string()).unwrap();
    let schema = super::project::core_schema();
    std::fs::write(folder.join("core-schema.json"), schema.to_string()).unwrap();
    std::fs::write(folder.join("page.html"), orb::page()).unwrap();
}

/// How early a recorded voice is noticed at different microphone levels.
#[test]
#[ignore = "needs CONTROL_VOICES, recordings separated by ;"]
fn control_ear() {
    use super::ear::{Ear, Hearing, RATE, loudness};
    for path in std::env::var("CONTROL_VOICES").unwrap().split(';') {
        let mut file = hound::WavReader::open(path).unwrap();
        let voice: Vec<i16> = file.samples::<i16>().map(Result::unwrap).collect();
        for gain in [1.0, 0.3, 0.1, 0.05, 0.03] {
            let mut ear = Ear::new();
            let mut first = [None; 2];
            let mut quiet_inside = 0;
            let mut noise = 7_u32;
            // A second of a quiet room first, as in life.
            let room = std::iter::repeat_n(0_i16, RATE as usize);
            let sound: Vec<i16> = room
                .chain(voice.iter().copied())
                .map(|sample| {
                    noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    let hiss = f64::from((noise >> 16) % 41) - 20.0;
                    (f64::from(sample) * gain + hiss) as i16
                })
                .collect();
            for (index, piece) in sound.chunks(RATE as usize / 50).enumerate() {
                let (hearing, _) = ear.hear(piece, None);
                let at = index as i64 * 20 - 1000;
                if hearing == Hearing::Stirring && first[0].is_none() {
                    first[0] = Some(at);
                }
                if hearing == Hearing::Speech && first[1].is_none() {
                    first[1] = Some(at);
                }
                quiet_inside += i32::from(first[1].is_some() && hearing == Hearing::Quiet);
            }
            println!(
                "gain {gain}: loudness {:.0}, noticed at {:?} ms, speech at {:?} ms, lost {} ms",
                loudness(&voice) * gain,
                first[0],
                first[1],
                quiet_inside * 20
            );
        }
    }
}

/// Whether a voice is noticed over our own coming back from the speakers.
#[test]
#[ignore = "needs CONTROL_OWN and CONTROL_VOICES, recordings separated by ;"]
fn control_echo() {
    use super::ear::{Ear, Hearing, RATE, loudness};
    let read = |path: &str| -> Vec<f64> {
        let mut file = hound::WavReader::open(path).unwrap();
        let samples = file.samples::<i16>();
        samples.map(|sample| f64::from(sample.unwrap())).collect()
    };
    let own = read(&std::env::var("CONTROL_OWN").unwrap());
    const PIECE: usize = RATE as usize / 50;
    let delay = RATE as usize / 8;
    for path in std::env::var("CONTROL_VOICES").unwrap().split(';') {
        let voice = read(path);
        for (share, gain) in [(0.0, 0.1), (0.05, 0.3), (0.2, 0.5), (0.5, 0.8), (1.0, 1.0)] {
            for start in [0.8, 2.5] {
                let start = (start * f64::from(RATE)) as usize;
                let mut ear = Ear::new();
                let (mut early, mut spoke) = (0, None);
                for from in (0..start + voice.len()).step_by(PIECE) {
                    let mixed: Vec<i16> = (from..from + PIECE)
                        .map(|at| {
                            let echo = at.checked_sub(delay).map(|at| own[at % own.len()]);
                            let theirs = at.checked_sub(start).and_then(|at| voice.get(at));
                            (echo.unwrap_or(0.0) * share + theirs.unwrap_or(&0.0) * gain) as i16
                        })
                        .collect();
                    let ours: Vec<i16> = (from..from + PIECE)
                        .map(|at| own[at % own.len()] as i16)
                        .collect();
                    let hearing = ear.hear(&mixed, Some(loudness(&ours))).0;
                    early += i32::from(from < start && hearing != Hearing::Quiet);
                    if from >= start && hearing == Hearing::Speech {
                        spoke = spoke.or(Some((from - start) * 1000 / RATE as usize));
                    }
                }
                println!(
                    "echo {share} voice {gain} from {} ms: false alarm {} ms, heard after {spoke:?} ms",
                    start * 1000 / RATE as usize,
                    early * 20,
                );
            }
        }
    }
}

fn carry_out(line: &str) {
    let (what, with) = line.split_once(':').unwrap_or((line, ""));
    note("script", || line.to_string());
    match what {
        "type" => submit_typed(with),
        "say" => super::ear::rehearsed::say(with),
        "wait" => std::thread::sleep(Duration::from_secs_f64(with.parse().unwrap())),
        _ => println!("unknown line: {line}"),
    }
}

fn follow(file: &std::path::Path) {
    let mut done = 0;
    loop {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        // The last piece has no line end yet and may still be growing.
        let lines: Vec<&str> = text.split('\n').collect();
        let whole = &lines[..lines.len() - 1];
        for line in &whole[done.min(whole.len())..] {
            match line.trim() {
                "quit" => return,
                line => carry_out(line),
            }
        }
        done = whole.len();
        std::thread::sleep(Duration::from_millis(60));
    }
}

#[test]
#[ignore = "talks to the real model and uses the real mouse"]
fn control_rehearsal() {
    let script = std::env::var("CONTROL_SCRIPT").unwrap_or_else(|_| "wait:10".to_string());
    let key = std::env::var("GEMINI_API_KEY").expect("GEMINI_API_KEY");
    std::env::var("CONTROL_ONLY").expect("CONTROL_ONLY, the programs it may touch");
    lock_unpoisoned(&crate::APP)
        .config
        .gemini_api_key
        .clone_from(&key);
    crate::initialization::set_process_dpi_awareness();
    let stop = Arc::new(AtomicBool::new(false));
    orb::show_orb();
    let session = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || run_with(&key, &stop, &Microphone::rehearsed()))
    };
    std::thread::sleep(Duration::from_secs(4));
    match script.strip_prefix("follow:") {
        Some(file) => follow(std::path::Path::new(file)),
        None => script.split('|').for_each(carry_out),
    }
    stop.store(true, Ordering::SeqCst);
    session.join().unwrap().unwrap();
    orb::hide_orb();
    std::thread::sleep(Duration::from_secs(1));
}

/// How much of our own voice the microphone lets through, with
/// `CONTROL_PLAIN` without Windows' help. Prints loudness only; nothing that
/// was heard is kept.
#[test]
#[ignore = "speaks aloud; needs CONTROL_OWN, a 24 kHz recording"]
fn control_microphone() {
    use super::ear::{RATE, loudness};
    use cpal::traits::DeviceTrait;
    let stop = Arc::new(AtomicBool::new(false));
    let output = crate::api::realtime_audio::concrete_default_output_device().unwrap();
    println!("speaking on: {}", output.description().unwrap().name());
    let microphone = Microphone::start(Arc::clone(&stop));
    let mut mouth = super::mouth::Mouth::new();
    let mut voice = Vec::new();
    let mut file = hound::WavReader::open(std::env::var("CONTROL_OWN").unwrap()).unwrap();
    for sample in file.samples::<i16>() {
        voice.extend(sample.unwrap().to_le_bytes());
    }
    std::thread::sleep(Duration::from_millis(1500));
    for (what, seconds) in [("quiet room", 1.5), ("first second", 1.0), ("later", 6.0)] {
        microphone.take();
        std::thread::sleep(Duration::from_secs_f64(seconds));
        let sound = microphone.take();
        let mut pieces: Vec<f64> = sound.chunks(RATE as usize / 50).map(loudness).collect();
        pieces.sort_by(f64::total_cmp);
        let at = |share: f64| pieces.get((pieces.len() as f64 * share) as usize);
        println!("{what}: usual {:.0?}, loud {:.0?}", at(0.5), at(0.95));
        if what == "quiet room" && std::env::var_os("CONTROL_MUTE").is_none() {
            mouth.speak(&voice);
            mouth.finish();
        }
    }
    stop.store(true, Ordering::SeqCst);
}

/// How long each way of looking at the screen takes. Only looks.
#[test]
#[ignore = "measures the screen as it is now"]
fn control_speed() {
    use crate::overlay::computer_control::eyes::{Eyes, Screen};
    crate::initialization::set_process_dpi_awareness();
    let eyes = Eyes::new().unwrap();
    let screen = Screen::in_use().unwrap();
    let measure = |what: &str, action: &dyn Fn()| {
        let mut times: Vec<f64> = (0..15)
            .map(|_| {
                let started = std::time::Instant::now();
                action();
                started.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "{what}: usual {:.0} ms, worst {:.0} ms",
            times[7], times[14]
        );
    };
    measure("glance", &|| drop(screen.glance()));
    measure("picture", &|| drop(screen.picture()));
    measure("whole look", &|| drop(eyes.look(screen)));
    for _ in 0..4 {
        println!("{:.0?}", eyes.sources(screen));
    }
    let count = eyes
        .look(screen)
        .unwrap()
        .notes
        .matches("written: ")
        .count();
    println!("lines with words that are only drawn: {count}");
    measure("find a missing name", &|| {
        eyes.find(screen, "no such control here", None);
    });
    measure("what has the focus", &|| drop(eyes.focused()));
}

/// What the window in front calls its controls. Only looks.
#[test]
#[ignore = "lists the window that is in front now"]
fn control_names() {
    use crate::overlay::computer_control::eyes::{Eyes, front};
    crate::initialization::set_process_dpi_awareness();
    println!("{:?}", front().map(|window| (window.title, window.area)));
    for line in Eyes::new().unwrap().everything_in_front() {
        println!("{line}");
    }
}

/// How many pages each open window shows, and how long it takes to know. Only
/// looks, and prints only numbers.
#[test]
#[ignore = "measures the windows that are open now"]
fn control_pages() {
    use crate::overlay::computer_control::eyes::{Eyes, titled};
    crate::initialization::set_process_dpi_awareness();
    let eyes = Eyes::new().unwrap();
    for window in titled() {
        let program = window.program().unwrap_or_default();
        let program = program.rsplit('\\').next().unwrap_or_default();
        let started = std::time::Instant::now();
        let (shown, behind, is_named) = eyes.count_pages(&window);
        println!(
            "{program}: {shown} shown, {behind} behind, named {is_named}, {} ms",
            started.elapsed().as_millis()
        );
    }
}

/// How much each open window reports, and how long that and a picture of it take.
/// Only looks, and prints only numbers.
#[test]
#[ignore = "measures the windows that are open now"]
fn control_elements() {
    use crate::overlay::computer_control::eyes::{Eyes, Wanted, titled};
    crate::initialization::set_process_dpi_awareness();
    let eyes = Eyes::new().unwrap();
    let all = Wanted::new("", "", false).unwrap();
    for window in titled() {
        let program = window.program().unwrap_or_default();
        let program = program.rsplit('\\').next().unwrap_or_default();
        let started = std::time::Instant::now();
        let found = eyes.elements(&window, &all);
        let took = started.elapsed().as_millis();
        let started = std::time::Instant::now();
        let words = eyes
            .text_of_window(&window)
            .map(|words| words.chars().count());
        let read = started.elapsed().as_millis();
        let started = std::time::Instant::now();
        let size = window.portrait().ok().map(|portrait| {
            let pixels = portrait.whole();
            (pixels.width, pixels.height)
        });
        let painted = started.elapsed().as_millis();
        let mut kinds = std::collections::BTreeMap::new();
        let (mut in_view, mut placed) = (0, 0);
        for element in found.iter().flat_map(|(found, _)| found) {
            *kinds.entry(element.kind).or_insert(0) += 1;
            in_view += usize::from(element.in_view);
            placed += usize::from(element.hold.place().is_some());
        }
        println!(
            "{program}: {in_view} in view, {placed} placed, {kinds:?}, {took} ms; text \
             {words:?} chars, {read} ms; picture {size:?}, {painted} ms, read {}",
            found.is_ok()
        );
    }
}

/// Tries a single way of working in a real program, without the voice model.
#[test]
#[ignore = "needs CONTROL_STEPS, a request as the model would send it; uses the real mouse"]
fn control_steps() {
    use crate::overlay::computer_control::hands::{Hands, Job, Work};
    use crate::overlay::computer_control::{judge::Judge, steps};
    std::env::var("CONTROL_ONLY").expect("CONTROL_ONLY, the programs it may touch");
    let judge = Judge::new(std::env::var("GEMINI_API_KEY").expect("GEMINI_API_KEY"));
    let request = serde_json::from_str(&std::env::var("CONTROL_STEPS").unwrap()).unwrap();
    crate::initialization::set_process_dpi_awareness();
    let hands = Hands::new(judge, Arc::default());
    hands.submit(Job {
        call: "1".to_string(),
        tool: "do".to_string(),
        work: Work::Steps(steps::parse(&request).unwrap()),
    });
    let report = std::iter::repeat_with(|| {
        std::thread::sleep(Duration::from_millis(20));
        hands.next_report()
    });
    println!("{}", report.flatten().next().unwrap().answer);
}
