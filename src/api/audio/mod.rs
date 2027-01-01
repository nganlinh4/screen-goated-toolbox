//! Audio recording, transcription, and streaming module.
//!
//! Split into submodules:
//! - `wav` - Interleaved PCM encoding
//! - `flac` - Lossless compression
//! - `upload` - Recordings as they are sent to a provider
//! - `utils` - PCM extraction, resampling, streaming window helpers
//! - `transcription` - API-based transcription (Gemini, Whisper/Groq)
//! - `gemini_live` - Real-time Gemini Live WebSocket streaming
//! - `recording` - Main recording functions

pub(crate) mod activity;
pub(crate) mod capture_buffer;
mod capture_device;
pub(crate) mod capture_diagnostics;
#[cfg(target_os = "windows")]
pub(crate) mod endpoint_id;
mod failure_notice;
pub(crate) mod flac;
mod gemini_live;
pub(crate) mod live_reconnect;
pub(crate) mod pcm;
pub(crate) mod pcm_capture;
mod recording;
pub(crate) mod retention;
mod transcription;
pub(crate) mod upload;
mod utils;
pub(crate) mod wav;

// Re-export public API
pub(crate) use gemini_live::record_and_stream_gemini_live;
pub use recording::{process_audio_file_request, record_audio_and_transcribe};
pub(crate) use transcription::{NoSpeech, execute_audio_block_cancellable};
pub use utils::resample_linear_i16;
pub use wav::encode_wav;
