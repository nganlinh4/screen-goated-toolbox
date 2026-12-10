//! wgpu's DX12 objects as this crate's `windows` COM interfaces, for the
//! export's cross-API work (shared fences, NT-handle imports, raw copies).
//! wgpu-hal builds on the same `windows` crate version, so each is a plain
//! COM clone that holds its own reference past the HAL borrow.

use windows::Win32::Graphics::Direct3D12 as d3d12;

pub(crate) fn wgpu_d3d12_device(device: &wgpu::Device) -> Option<d3d12::ID3D12Device> {
    // SAFETY: the HAL device is only borrowed for the clone.
    let hal = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }?;
    Some(hal.raw_device().clone())
}

/// The DX12 queue wgpu submits on.
pub(crate) fn wgpu_d3d12_queue(device: &wgpu::Device) -> Option<d3d12::ID3D12CommandQueue> {
    // SAFETY: the HAL device is only borrowed for the clone.
    let hal = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }?;
    Some(hal.raw_queue().clone())
}

pub(super) fn wgpu_d3d12_resource(texture: &wgpu::Texture) -> Option<d3d12::ID3D12Resource> {
    // SAFETY: the HAL texture is only borrowed for the clone.
    let hal = unsafe { texture.as_hal::<wgpu::hal::api::Dx12>() }?;
    Some(unsafe { hal.raw_resource() }.clone())
}
