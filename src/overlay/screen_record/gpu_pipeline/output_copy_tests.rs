//! The zero-copy encode path copies the export output into the encode ring:
//! wgpu's DX12 output texture (`Bgra8UnormSrgb` with a `Bgra8Unorm` view,
//! so its resource is `B8G8R8A8_UNORM_SRGB` where the driver supports
//! casting fully typed formats and `B8G8R8A8_TYPELESS` elsewhere) into a
//! D3D11-created `B8G8R8A8_UNORM` shared texture. D3D12 copies between
//! formats of one typeless family byte for byte, so the encoder must receive
//! exactly the bytes the CPU readback path sees. Both resource shapes run
//! here: the device's own, and TYPELESS through `simulate_no_format_casting`.
//!
//! wgpu-core's debug assertions reject the `UNKNOWN` start state the encode
//! ring is imported with (release builds compile them out), so run these
//! tests with them off for wgpu-core:
//!
//! ```text
//! cargo test --manifest-path native/recorder_worker/Cargo.toml --locked \
//!   --config "profile.test.package.wgpu-core.debug-assertions=false" \
//!   -- --ignored output_copy_tests
//! ```

use std::sync::atomic::AtomicBool;

use windows::Win32::Graphics::Direct3D11::ID3D11Multithread;
use windows::Win32::Graphics::Direct3D12 as d3d12;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
};
use windows::Win32::Graphics::Dxgi::IDXGIKeyedMutex;
use windows::core::Interface;

use super::ring_buffers::try_create_gpu_output_ring;
use super::shared_slots::PendingSurface;
use super::{CompositorUniforms, GpuCompositor};
use crate::overlay::screen_record::d3d_interop::{
    D3D11Readback, KeyedMutexGuard, create_d3d11_device_on_adapter,
};
use crate::overlay::screen_record::gpu_export::{simulate_no_format_casting, wgpu_d3d12_device};

const WIDTH: u32 = 256;
const HEIGHT: u32 = 16;

/// A black-to-white gradient across the width: every encoded level once.
fn gradient_scene() -> CompositorUniforms {
    let mut uniforms = CompositorUniforms::test_scene(WIDTH, HEIGHT);
    uniforms.gradient_color2 = [1.0, 1.0, 1.0, 1.0];
    // The video sits off the canvas.
    uniforms.video_offset = [10.0, 10.0];
    uniforms
}

fn new_compositor() -> GpuCompositor {
    GpuCompositor::new(WIDTH, HEIGHT, 8, 8, 1, 1, &AtomicBool::new(false)).unwrap()
}

fn casts_fully_typed_formats(device: &d3d12::ID3D12Device) -> bool {
    let mut options = d3d12::D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
    let queried = unsafe {
        device.CheckFeatureSupport(
            d3d12::D3D12_FEATURE_D3D12_OPTIONS3,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    };
    queried.is_ok() && options.CastingFullyTypedFormatSupported.as_bool()
}

/// Error messages the D3D12 debug layer stored since the last clear.
fn d3d12_errors(queue: &d3d12::ID3D12InfoQueue) -> Vec<String> {
    let mut errors = Vec::new();
    unsafe {
        for index in 0..queue.GetNumStoredMessages() {
            let mut length: usize = 0;
            if queue.GetMessage(index, None, &mut length).is_err() || length == 0 {
                continue;
            }
            // u64 storage keeps the message aligned for its pointer fields.
            let mut storage = vec![0u64; length.div_ceil(8)];
            let message = storage.as_mut_ptr().cast::<d3d12::D3D12_MESSAGE>();
            if queue.GetMessage(index, Some(message), &mut length).is_err() {
                continue;
            }
            let message = &*message;
            if message.Severity.0 <= d3d12::D3D12_MESSAGE_SEVERITY_ERROR.0 {
                errors.push(
                    std::ffi::CStr::from_ptr(message.pDescription.cast())
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    errors
}

/// Renders the gradient, checks what the CPU readback path sees, then writes
/// the output into a shared encode slot as `render_thread.rs` does and reads
/// it as the encode thread does.
fn assert_encode_ring_receives_the_output_bytes(compositor: &mut GpuCompositor) {
    let cancel = AtomicBool::new(false);
    compositor.render_to_output(&gradient_scene(), true, None);
    compositor.enqueue_output_readback().unwrap();
    let mut expected = Vec::new();
    compositor.readback_output(&mut expected, &cancel).unwrap();
    // Canvas stops mix in encoded sRGB: column x holds level (x + 0.5) / 256 * 255.
    // One sRGB conversion too many or too few is off by up to 70 levels.
    let pixels = expected.as_chunks::<4>().0;
    for (x, pixel) in pixels.iter().take(WIDTH as usize).enumerate() {
        let level = (x as f32 + 0.5) / WIDTH as f32 * 255.0;
        assert!(
            (f32::from(pixel[1]) - level).abs() <= 1.0,
            "column {x}: {} vs {level:.1}",
            pixel[1]
        );
    }

    let d3d12_device = wgpu_d3d12_device(compositor.device()).expect("DX12 backend");
    let info_queue = d3d12_device.cast::<d3d12::ID3D12InfoQueue>().ok();
    println!("D3D12 debug layer active: {}", info_queue.is_some());

    // The encode device, created exactly as the pipeline creates it.
    let luid = unsafe { d3d12_device.GetAdapterLuid() };
    let (device, context) = create_d3d11_device_on_adapter(luid).unwrap();
    let multithread: ID3D11Multithread = device.cast().unwrap();
    unsafe {
        let _ = multithread.SetMultithreadProtected(true);
    }
    let ring = try_create_gpu_output_ring(&device, compositor.device(), WIDTH, HEIGHT)
        .expect("shared encode ring");

    // The render thread's write.
    if let Some(queue) = &info_queue {
        unsafe { queue.ClearStoredMessages() };
    }
    let mut surface = PendingSurface::acquire(&ring.dx12_keyed_mutexes, 0, &cancel).unwrap();
    surface.mark_submitted();
    compositor.copy_output_to_shared(&ring.wgpu_textures[0]);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    compositor.queue().on_submitted_work_done(move || {
        let _ = done_tx.send(());
    });
    crate::overlay::screen_record::gpu_export::wait::wait_for_callback(
        compositor.device(),
        &done_rx,
        &cancel,
        || compositor.check_health(),
    )
    .unwrap();
    surface.release_after_completion().unwrap();
    if let Some(queue) = &info_queue {
        let errors = d3d12_errors(queue);
        assert!(errors.is_empty(), "D3D12 rejected the copy: {errors:#?}");
    }

    // The encode thread's read, under the same keyed mutex.
    let shared = &ring.shared_buffers[0].texture;
    let mutex: IDXGIKeyedMutex = shared.cast().unwrap();
    let guard = KeyedMutexGuard::acquire(&mutex, 0, &cancel).unwrap();
    let readback =
        D3D11Readback::new(&device, &context, WIDTH, HEIGHT, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
    let mut received = Vec::new();
    readback.readback(shared, &mut received).unwrap();
    guard.release_after_completion().unwrap();

    assert!(
        received == expected,
        "the encode ring must receive the output bytes unchanged"
    );
}

#[test]
#[ignore = "renders on the GPU; needs wgpu-core without debug assertions (module docs)"]
fn the_encode_ring_receives_the_output_bytes_unchanged() {
    let mut compositor = new_compositor();
    let device = wgpu_d3d12_device(compositor.device()).expect("DX12 backend");
    let (expected, shape): (DXGI_FORMAT, _) = if casts_fully_typed_formats(&device) {
        (
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            "UNORM_SRGB, fully typed casting",
        )
    } else {
        (DXGI_FORMAT_B8G8R8A8_TYPELESS, "TYPELESS, no casting")
    };
    println!("device output resource: B8G8R8A8_{shape}");
    assert_eq!(compositor.output_resource_format(), expected);
    assert_encode_ring_receives_the_output_bytes(&mut compositor);
}

#[test]
#[ignore = "renders on the GPU; needs wgpu-core without debug assertions (module docs)"]
fn a_typeless_output_reaches_the_encode_ring_unchanged() {
    let mut compositor = simulate_no_format_casting(new_compositor);
    assert_eq!(
        compositor.output_resource_format(),
        DXGI_FORMAT_B8G8R8A8_TYPELESS
    );
    assert_encode_ring_receives_the_output_bytes(&mut compositor);
}
