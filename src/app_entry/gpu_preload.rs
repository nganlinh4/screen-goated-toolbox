//! Loads the graphics driver while the rest of startup runs.
//!
//! Opening the first Direct3D 12 device loads the driver of the GPU behind the main display,
//! which is the longest step of a launch. A process has one device per GPU, so the settings
//! window gets this one as soon as it asks.

use std::sync::mpsc::{Receiver, channel};

use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D12::{ID3D12Device, PFN_D3D12_CREATE_DEVICE};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{IUnknown, Interface as _, s, w};

/// Holds the device until dropped, which must not happen before the window has its own.
pub(super) struct GpuPreload {
    _device: Receiver<ID3D12Device>,
}

pub(super) fn begin() -> GpuPreload {
    let (device, _device) = channel();
    crate::bg_thread::spawn(move || {
        // Without a device here the window opens its own and reports any failure.
        if let Ok(opened) = open_display_gpu() {
            let _ = device.send(opened);
        }
    });
    GpuPreload { _device }
}

fn open_display_gpu() -> windows::core::Result<ID3D12Device> {
    unsafe {
        // The same GPU the window picks: DXGI lists the main display's first.
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let adapter: IUnknown = factory.EnumAdapters1(0)?.cast()?;
        let library = LoadLibraryExW(w!("d3d12.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let entry = GetProcAddress(library, s!("D3D12CreateDevice"))
            .ok_or_else(windows::core::Error::from_thread)?;
        // SAFETY: this is the documented signature of the export.
        let create: PFN_D3D12_CREATE_DEVICE = std::mem::transmute(entry);
        let mut device = None::<ID3D12Device>;
        if let Some(create) = create {
            create(
                windows::core::Ref::from(&Some(adapter)),
                D3D_FEATURE_LEVEL_11_0,
                &ID3D12Device::IID,
                (&raw mut device).cast(),
            )
            .ok()?;
        }
        device.ok_or_else(windows::core::Error::empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_device_for_the_display_gpu_is_the_same_one() {
        let (Ok(first), Ok(second)) = (open_display_gpu(), open_display_gpu()) else {
            return; // A PC without a Direct3D 12 GPU has nothing to share.
        };
        assert_eq!(first.as_raw(), second.as_raw());
    }
}
