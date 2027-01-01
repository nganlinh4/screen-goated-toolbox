#![expect(unsafe_code)]

use std::borrow::Cow;

/// Create a Direct3D 12 module from bytecode compiled from validated, pinned WGSL at
/// build time, so a launch neither compiles shaders nor loads a shader compiler. The binding maps in `build.rs` mirror the two fixed pipeline
/// layouts in this crate. Device-loss recovery calls this same constructor for
/// every replacement device, so no device-owned shader state survives a loss.
pub(crate) fn precompiled(
    device: &wgpu::Device,
    label: &'static str,
    entry_point: &'static str,
    bytecode: &'static [u8],
) -> wgpu::ShaderModule {
    let descriptor = wgpu::ShaderModuleDescriptorPassthrough {
        label: Some(label),
        entry_points: Cow::Owned(vec![wgpu::PassthroughShaderEntryPoint {
            name: Cow::Borrowed(entry_point),
            workgroup_size: (0, 0, 0),
        }]),
        // The runtime accepts shader model 5.1 bytecode wherever it accepts DXIL.
        dxil: Some(Cow::Borrowed(bytecode)),
        ..Default::default()
    };

    // SAFETY: build.rs parses and validates the tracked WGSL and compiles this
    // bytecode with binding maps matching the fixed layouts used by Renderer and
    // CaptureState. Each descriptor declares its exact single entry point.
    unsafe { device.create_shader_module_passthrough(descriptor) }
}
