//! Puts a grid of premultiplied cells on a transparent window, each cell enlarged to a
//! crisp square of pixels by the desktop compositor.

use super::placement::Placement;
use crate::overlay::compositor_renderer::with_d3d_device;
use eframe::egui::Color32;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, DCompositionCreateDevice,
    IDCompositionDevice, IDCompositionTarget,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain2,
};
use windows::core::Interface;

pub(super) struct Presenter {
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain2,
    /// Signalled whenever the compositor is ready for another picture.
    ready: OwnedHandle,
    row_bytes: u32,
    // The visual tree lives as long as these do.
    _composition: IDCompositionDevice,
    _target: IDCompositionTarget,
}

impl Presenter {
    pub(super) fn new(window: HWND, placement: &Placement) -> windows::core::Result<Self> {
        with_d3d_device(false, |device| unsafe {
            Self::build(device, window, placement)
        })
    }

    unsafe fn build(
        device: &ID3D11Device,
        window: HWND,
        placement: &Placement,
    ) -> windows::core::Result<Self> {
        let (width, height) = (placement.grid.0 as u32, placement.grid.1 as u32);
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
            ..Default::default()
        };
        unsafe {
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let swap_chain: IDXGISwapChain2 = factory
                .CreateSwapChainForComposition(device, &desc, None)?
                .cast()?;
            swap_chain.SetMaximumFrameLatency(1)?;
            let ready = crate::win_raii::own_handle(swap_chain.GetFrameLatencyWaitableObject())
                .ok_or_else(windows::core::Error::from_thread)?;

            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = composition.CreateTargetForHwnd(window, true)?;
            let visual = composition.CreateVisual()?;
            let cell = placement.cell as f32;
            visual.SetContent(&swap_chain)?;
            let enlarge = composition.CreateScaleTransform()?;
            enlarge.SetScaleX2(cell)?;
            enlarge.SetScaleY2(cell)?;
            visual.SetTransform(&enlarge)?;
            visual.SetBitmapInterpolationMode(
                DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            )?;
            target.SetRoot(&visual)?;
            composition.Commit()?;
            Ok(Self {
                context: device.GetImmediateContext()?,
                swap_chain,
                ready,
                row_bytes: width * size_of::<Color32>() as u32,
                _composition: composition,
                _target: target,
            })
        }
    }

    pub(super) fn ready_handle(&self) -> HANDLE {
        HANDLE(self.ready.as_raw_handle())
    }

    /// Shows `cells` and keeps them up for `refreshes` monitor refreshes.
    pub(super) fn show(&self, cells: &[Color32], refreshes: u32) -> windows::core::Result<()> {
        unsafe {
            let buffer: ID3D11Texture2D = self.swap_chain.GetBuffer(0)?;
            self.context.UpdateSubresource(
                &buffer,
                0,
                None,
                cells.as_ptr().cast(),
                self.row_bytes,
                0,
            );
            self.swap_chain.Present(refreshes, DXGI_PRESENT(0)).ok()
        }
    }
}
