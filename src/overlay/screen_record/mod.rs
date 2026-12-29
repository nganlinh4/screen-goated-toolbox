#[cfg(feature = "recorder-worker")]
include!("worker.rs");

#[cfg(not(feature = "recorder-worker"))]
include!("host.rs");

pub(crate) mod cursor_cache;
mod media_cache;
#[path = "ipc/audio_waveform_cache.rs"]
pub(crate) mod waveform_cache;
