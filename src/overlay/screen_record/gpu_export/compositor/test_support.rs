//! Test seam for the export output resource.
//!
//! The output is `Bgra8UnormSrgb` with a `Bgra8Unorm` view. A device that
//! casts fully typed formats (D3D12 OPTIONS3 `CastingFullyTypedFormatSupported`)
//! gets a `B8G8R8A8_UNORM_SRGB` resource from wgpu-hal; any other gets
//! `B8G8R8A8_TYPELESS`. [`simulate_no_format_casting`] gives compositors
//! created on this thread the second resource on any DX12 device, so tests
//! run both shapes on one machine.

use std::cell::Cell;

use windows::Win32::Graphics::Direct3D12 as d3d12;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_SAMPLE_DESC,
};

use super::super::dx12_handles::{wgpu_d3d12_device, wgpu_d3d12_resource};
use super::GpuCompositor;

thread_local! {
    /// While simulating, how many outputs were created; `None` lets the
    /// device decide.
    static NO_FORMAT_CASTING: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Runs `body` as on a device without fully typed format casting: every
/// compositor it creates on this thread gets a TYPELESS output resource.
/// Fails if `body` created none, so a test cannot pass without the seam.
pub(crate) fn simulate_no_format_casting<R>(body: impl FnOnce() -> R) -> R {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            NO_FORMAT_CASTING.with(|flag| flag.set(None));
        }
    }
    NO_FORMAT_CASTING.with(|flag| flag.set(Some(0)));
    let _restore = Restore;
    let result = body();
    let created = NO_FORMAT_CASTING.with(Cell::get).unwrap_or(0);
    assert!(created > 0, "no export output was created on this thread");
    result
}

/// The simulated output, or `None` to let the device decide.
pub(super) fn create_simulated_output(
    device: &wgpu::Device,
    desc: &wgpu::TextureDescriptor<'_>,
) -> Option<Result<wgpu::Texture, String>> {
    let created = NO_FORMAT_CASTING.with(Cell::get)?;
    NO_FORMAT_CASTING.with(|flag| flag.set(Some(created + 1)));
    Some(create_typeless_output(device, desc))
}

/// What wgpu-hal's DX12 `create_texture` makes for this descriptor without
/// casting support: the format's typeless family, render-target flags from
/// the usage, a default heap, and the COMMON state.
fn create_typeless_output(
    device: &wgpu::Device,
    desc: &wgpu::TextureDescriptor<'_>,
) -> Result<wgpu::Texture, String> {
    assert_eq!(desc.format, wgpu::TextureFormat::Bgra8UnormSrgb);
    assert!(desc.usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT));
    let d3d12_device = wgpu_d3d12_device(device).ok_or("a TYPELESS output needs DX12")?;
    let raw_desc = d3d12::D3D12_RESOURCE_DESC {
        Dimension: d3d12::D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Alignment: 0,
        Width: u64::from(desc.size.width),
        Height: desc.size.height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_B8G8R8A8_TYPELESS,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: d3d12::D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: d3d12::D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    };
    let heap = d3d12::D3D12_HEAP_PROPERTIES {
        Type: d3d12::D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let mut resource: Option<d3d12::ID3D12Resource> = None;
    unsafe {
        d3d12_device.CreateCommittedResource(
            &heap,
            d3d12::D3D12_HEAP_FLAG_NONE,
            &raw_desc,
            d3d12::D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut resource,
        )
    }
    .map_err(|error| format!("CreateCommittedResource: {error}"))?;
    let resource = resource.ok_or("CreateCommittedResource returned no resource")?;
    let hal_texture = unsafe {
        wgpu::hal::dx12::Device::texture_from_raw(
            resource,
            desc.format,
            desc.dimension,
            desc.size,
            desc.mip_level_count,
            desc.sample_count,
        )
    };
    // A new resource starts in COMMON, the state wgpu tracks new textures from.
    Ok(unsafe {
        device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
            hal_texture,
            desc,
            wgpu::TextureUses::UNINITIALIZED,
        )
    })
}

impl GpuCompositor {
    /// The DXGI format of the output's D3D12 resource.
    pub(crate) fn output_resource_format(&self) -> DXGI_FORMAT {
        let resource = wgpu_d3d12_resource(&self.output_texture).expect("DX12 output resource");
        unsafe { resource.GetDesc() }.Format
    }
}
