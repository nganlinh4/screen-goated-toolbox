#[cfg(test)]
mod background_parity_tests;
mod cache;
mod compositor;
#[cfg(test)]
mod cursor_shadow_parity_tests;
mod cursors;
mod dx12_handles;
#[cfg(test)]
mod frame_parity_tests;
mod limits;
#[cfg(test)]
mod overlay_batch_tests;
mod setup;
mod shader;
pub(crate) mod wait;
mod webcam;

#[cfg(test)]
pub(crate) use compositor::simulate_no_format_casting;
pub use compositor::{CompositorUniforms, GpuCompositor};
pub(crate) use dx12_handles::{wgpu_d3d12_device, wgpu_d3d12_queue};
pub(crate) use setup::prewarm_shared_gpu_context;
pub use setup::{CompositorUniformParams, create_uniforms};
pub(crate) use setup::{diagnostic_context, diagnostic_device_loss};
