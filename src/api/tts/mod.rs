//! Text-to-Speech using Gemini Live API
//!
//! This module provides persistent TTS capabilities using Gemini's native
//! audio model. The WebSocket connection is maintained at app startup
//! for instant speech synthesis with minimal latency.

pub mod edge_voices;
#[cfg(not(feature = "recorder-worker"))]
pub(crate) mod failure;
pub mod instance;
pub mod manager;
#[cfg(not(feature = "recorder-worker"))]
pub mod player;
pub mod types;
pub mod utils;
pub mod websocket;
pub mod worker;
#[cfg(not(feature = "recorder-worker"))]
pub mod wsola;

// Re-export public API for backward compatibility
pub use instance::TTS_MANAGER;
#[cfg(not(feature = "recorder-worker"))]
pub use manager::TtsManager;

/// Initialize the TTS system - call this at app startup
pub fn init_tts() {
    // Spawn 1 Player Thread
    #[cfg(not(feature = "recorder-worker"))]
    {
        let manager = TTS_MANAGER.clone();
        crate::bg_thread::spawn(move || {
            player::run_player_thread(manager);
        });
    }

    // Spawn 2 Socket Worker Threads (Parallel Fetching)
    for _ in 0..2 {
        let manager = TTS_MANAGER.clone();
        crate::bg_thread::spawn(move || {
            worker::run_socket_worker(manager);
        });
    }

    // Pre-connect Gemini TTS WebSocket for instant first use
    if automatic_warmup_enabled(crate::paths::runtime_state_root().is_some()) {
        crate::bg_thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(2)); // let app settle first
            if let Ok(app) = crate::APP.lock() {
                let key = app.config.gemini_api_key.clone();
                if !key.trim().is_empty() {
                    worker::start_warm_up_public(key);
                }
            }
        });
    }
}

fn automatic_warmup_enabled(isolated: bool) -> bool {
    !isolated
}

#[cfg(test)]
mod startup_tests {
    use super::automatic_warmup_enabled;

    #[test]
    fn isolated_startup_does_not_preconnect_speech() {
        assert!(!automatic_warmup_enabled(true));
        assert!(automatic_warmup_enabled(false));
    }
}
