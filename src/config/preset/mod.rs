//! Preset module - Preset and ProcessingBlock definitions.
//!
//! This module provides:
//! - `ProcessingBlock`: A single processing step in a chain
//! - `Preset`: A complete workflow configuration
//! - `defaults`: Built-in presets, read from `catalog/presets.json`

mod block;
pub mod defaults;
pub mod order;
#[allow(clippy::module_inception)]
mod preset;

pub use block::ProcessingBlock;
pub use preset::Preset;
#[cfg(not(feature = "recorder-worker"))]
pub use preset::WindowGeometry;
pub(crate) use preset::generate_preset_id;

// Re-export default preset functions for convenience
pub use defaults::get_default_presets;
