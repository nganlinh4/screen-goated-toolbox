//! Shared headless-egui test boundaries.

use eframe::egui;

pub(crate) fn painted_labels(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    fn collect(shape: &egui::epaint::Shape, labels: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(value) => labels.push((
                value.galley.text().to_string(),
                value.galley.rect.translate(value.pos.to_vec2()),
            )),
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, labels);
                }
            }
            _ => {}
        }
    }
    let mut labels = Vec::new();
    for shape in &output.shapes {
        collect(&shape.shape, &mut labels);
    }
    labels
}

pub(crate) fn run_ui(
    context: &eframe::egui::Context,
    input: eframe::egui::RawInput,
    run: impl FnMut(&mut eframe::egui::Ui),
) -> eframe::egui::FullOutput {
    let mut output = context.run_ui(input, run);
    // Headless tests inspect layout state but have no renderer to upload or
    // release textures. Explicitly consume that renderer-owned work.
    output.textures_delta.clear();
    output
}

pub(crate) fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    use std::sync::Arc;
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            std::task::Poll::Ready(output) => return output,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

pub(crate) fn native_device() -> (wgpu::Device, wgpu::Queue) {
    let options = crate::app_entry::native_options_for_wgpu(egui::ViewportBuilder::default());
    let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = options.wgpu_options.wgpu_setup else {
        panic!("settings must provide a native device configuration");
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: setup.power_preference,
        ..Default::default()
    }))
    .expect("native DX12 adapter");
    block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
        .expect("native capture device")
}

/// Render a headless egui frame through the shipping DX12 renderer. The caller
/// provides a fresh context, so the first frame owns all of its texture uploads.
pub(crate) fn capture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    ctx: &eframe::egui::Context,
    mut frame: eframe::egui::FullOutput,
    width: u32,
    height: u32,
) -> anyhow::Result<image::RgbaImage> {
    use eframe::egui_wgpu::{Renderer, ScreenDescriptor};
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(device, format, Default::default());
    let screen = ScreenDescriptor {
        size_in_pixels: [width, height],
        pixels_per_point: frame.pixels_per_point,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native-ui-test"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    for (id, deltas) in &frame.textures_delta.set {
        for delta in deltas {
            renderer.update_texture(device, queue, *id, delta);
        }
    }
    // This renderer and all of its textures are dropped after the one readback.
    frame.textures_delta.clear();
    let primitives = ctx.tessellate(frame.shapes, frame.pixels_per_point);
    let mut encoder = device.create_command_encoder(&Default::default());
    let extra = renderer.update_buffers(device, queue, &mut encoder, &primitives, &screen);
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native-ui-test"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &texture.create_view(&Default::default()),
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        renderer.render(&mut pass.forget_lifetime(), &primitives, &screen);
    }
    let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("native-ui-test-readback"),
        size: u64::from(stride) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    queue.submit(extra.into_iter().chain([encoder.finish()]));
    let (tx, rx) = std::sync::mpsc::channel();
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, move |status| {
        let _ = tx.send(status);
    });
    let wait = std::time::Duration::from_secs(15);
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(wait),
    })?;
    rx.recv_timeout(wait)??;
    let data = slice.get_mapped_range()?;
    let mut image = image::RgbaImage::new(width, height);
    for (row, dst) in data
        .chunks_exact(stride as usize)
        .zip(image.chunks_exact_mut(width as usize * 4))
    {
        dst.copy_from_slice(&row[..dst.len()]);
    }
    Ok(image)
}
