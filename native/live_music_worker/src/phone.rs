//! Plays the models on a phone, with the parts of it that are made for this: 8-bit
//! instructions of the processor for the composer, the graphics chip for the sound.

mod codes;
mod composer;
mod cores;
#[cfg(target_os = "android")]
mod device;
mod layers;
mod math;
mod matrix;
mod meaning;
mod memory;
mod rows;
mod sampler;
mod tables;
mod team;
mod waves;
mod wishes;

#[cfg(target_os = "android")]
pub use device::Stage;
#[cfg(target_os = "android")]
pub(crate) use device::{Composer, Meaning, Sound, host_left, leave, log};

/// Steps of music that wait to become sound. The decoder takes a whole block at once, and
/// the composer goes on meanwhile.
#[cfg(target_os = "android")]
pub(crate) const WAITING: usize = sgt_live_music_protocol::STEPS_PER_BLOCK;

/// The folder with the phone's models and the files of
/// `scripts/live_music_phone_reference.py`, for the tests that need them.
#[cfg(test)]
fn test_models() -> std::path::PathBuf {
    std::env::var_os("SGT_MUSIC_PHONE_MODELS")
        .expect("SGT_MUSIC_PHONE_MODELS")
        .into()
}
