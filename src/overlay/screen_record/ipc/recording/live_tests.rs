//! Records the real display. Run by hand: the picture never leaves this PC, no sound or
//! camera is recorded, and the file is deleted.

use super::super::super::recording_journal;
use super::*;
use std::time::{Duration, Instant};

#[test]
#[ignore = "records the interactive Windows desktop for two seconds"]
fn a_display_recording_stops_promptly_with_a_complete_file() {
    let _claims = super::super::recording_state::CLAIM_TEST_LOCK
        .lock()
        .unwrap();
    let args = serde_json::json!({
        "targetType": "monitor", "targetId": "0", "fps": 60, "includeCursor": false,
        "deviceAudioEnabled": false, "micEnabled": false, "webcamEnabled": false,
    });
    for round in 1..=3 {
        recording_journal::begin(1).expect("claim the live recording");
        let starting = Instant::now();
        handle_start_recording(&args).expect("start a display recording");
        let started = starting.elapsed();
        std::thread::sleep(Duration::from_secs(2));
        let stopping = Instant::now();
        let result = handle_stop_recording().expect("stop the display recording");
        let stopped = stopping.elapsed();
        recording_journal::clear().expect("release the live recording");
        let video = result["videoFilePath"].as_str().expect("recorded video");
        let size = std::fs::metadata(video).expect("recorded file").len();
        println!("[Live] round={round} start={started:?} stop={stopped:?} bytes={size} {video}");
        assert!(size > 10_000);
        assert!(stopped < Duration::from_secs(3));
        if std::env::var_os("SGT_KEEP_LIVE_RECORDING").is_none() {
            std::fs::remove_file(video).expect("delete the live recording");
        }
    }
}
