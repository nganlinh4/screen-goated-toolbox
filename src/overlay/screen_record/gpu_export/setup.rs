use bytemuck::{Pod, Zeroable};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Once};
use wgpu::util::DeviceExt;

mod uniforms;

use super::compositor::CompositorUniforms;
use super::shader::{compositor_shader, overlay_shader, webcam_shader};
pub use uniforms::{CompositorUniformParams, create_uniforms};

pub(super) const OUTPUT_TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
/// The output's non-sRGB view. Layers the Canvas preview composites on
/// encoded sRGB values (overlays, the webcam, motion-blur averaging) blend
/// through it so the hardware blend runs on those same values.
pub(super) const ENCODED_OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
/// The baked overlay atlas keeps its encoded Canvas values for that blend.
pub(super) const OVERLAY_ATLAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Vertex {
    position: [f32; 2],
    tex_coords: [f32; 2],
}

/// Per-vertex data for the overlay atlas pipeline.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct OverlayVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub alpha: f32,
    pub _pad: f32, // align to 4 floats
}

pub(super) const QUAD_VERTICES: &[Vertex] = &[
    Vertex {
        position: [-1.0, -1.0],
        tex_coords: [0.0, 1.0],
    },
    Vertex {
        position: [1.0, -1.0],
        tex_coords: [1.0, 1.0],
    },
    Vertex {
        position: [1.0, 1.0],
        tex_coords: [1.0, 0.0],
    },
    Vertex {
        position: [-1.0, -1.0],
        tex_coords: [0.0, 1.0],
    },
    Vertex {
        position: [1.0, 1.0],
        tex_coords: [1.0, 0.0],
    },
    Vertex {
        position: [-1.0, 1.0],
        tex_coords: [0.0, 0.0],
    },
];

pub(super) struct SharedGpuContext {
    pub failed: Arc<AtomicBool>,
    pub device: Arc<wgpu::Device>,
    pub queue: Arc<wgpu::Queue>,
    pub pipeline: wgpu::RenderPipeline,
    pub accumulate_pipeline: wgpu::RenderPipeline,
    pub overlay_pipeline: wgpu::RenderPipeline,
    pub webcam_pipeline: wgpu::RenderPipeline,
    pub vertex_buffer: wgpu::Buffer,
    pub uniform_layout: wgpu::BindGroupLayout,
    pub texture_layout: wgpu::BindGroupLayout,
    pub background_overlay_layout: wgpu::BindGroupLayout,
    pub atlas_texture_layout: wgpu::BindGroupLayout,
    pub webcam_uniform_layout: wgpu::BindGroupLayout,
}

static SHARED_GPU_CONTEXT: LazyLock<super::cache::ContextCache<SharedGpuContext>> =
    LazyLock::new(super::cache::ContextCache::new);

pub(crate) fn diagnostic_context() -> serde_json::Value {
    SHARED_GPU_CONTEXT.ready_snapshot().map_or(serde_json::Value::Null, |(context, generation)| {
        serde_json::json!({"generation": generation, "failed": context.failed.load(Ordering::Acquire)})
    })
}

pub(crate) fn diagnostic_device_loss() -> Result<serde_json::Value, String> {
    let (context, generation) = SHARED_GPU_CONTEXT
        .ready_snapshot()
        .ok_or("GPU context is not ready")?;
    context.device.destroy();
    Ok(serde_json::json!({"destroyedGeneration": generation}))
}

fn create_shared_gpu_context() -> Result<SharedGpuContext, String> {
    let request_adapter = |instance: &wgpu::Instance| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()
    };

    #[cfg(target_os = "windows")]
    let preferred_backends = wgpu::Backends::DX12;
    #[cfg(not(target_os = "windows"))]
    let preferred_backends = wgpu::Backends::all();

    let mut descriptor = wgpu::InstanceDescriptor {
        backends: preferred_backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    };
    // The default prefers whatever dxcompiler.dll the PC has, which nobody tested with SGT.
    descriptor.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    let instance = wgpu::Instance::new(descriptor);
    #[cfg(target_os = "windows")]
    let mut adapter = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::DX12))
        .into_iter()
        .find(|candidate| candidate.get_info().vendor == 0x10DE);
    #[cfg(not(target_os = "windows"))]
    let mut adapter = None;

    if adapter.is_none() {
        adapter = request_adapter(&instance);
    }
    if adapter.is_none() {
        let fallback_instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        adapter = request_adapter(&fallback_instance);
        // Last resort: software (WARP) adapter — always available on Windows.
        if adapter.is_none() {
            adapter = pollster::block_on(fallback_instance.request_adapter(
                &wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::None,
                    compatible_surface: None,
                    force_fallback_adapter: true,
                    apply_limit_buckets: false,
                },
            ))
            .ok();
        }
    }
    let adapter = adapter.ok_or("Failed to find GPU adapter")?;
    let adapter_info = adapter.get_info();
    println!(
        "[Export][GPU] Selected backend={:?} vendor=0x{:04x} device=0x{:04x} name={} driver={}",
        adapter_info.backend,
        adapter_info.vendor,
        adapter_info.device,
        adapter_info.name,
        adapter_info.driver
    );

    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("SGT GPU Compositor"),
        required_features: wgpu::Features::empty(),
        required_limits: super::limits::export_device_limits(&adapter.limits()),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|e| format!("Failed to create device: {}", e))?;

    let device = Arc::new(device);
    let queue = Arc::new(queue);
    let failed = Arc::new(AtomicBool::new(false));
    let callback_lost = Arc::clone(&failed);
    device.set_device_lost_callback(move |reason, message| {
        callback_lost.store(true, Ordering::Release);
        crate::log_info!("[Export][GPU] device lost: {reason:?}: {message}");
    });
    let callback_error = Arc::clone(&failed);
    device.on_uncaptured_error(Arc::new(move |error| {
        callback_error.store(true, Ordering::Release);
        crate::log_info!("[Export][GPU] uncaptured device error: {error}");
    }));

    let scopes = super::limits::ResourceErrorScopes::new(&device);

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Compositor Shader"),
        source: wgpu::ShaderSource::Wgsl(compositor_shader().into()),
    });

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Vertex Buffer"),
        contents: bytemuck::cast_slice(QUAD_VERTICES),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Uniform Layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(
                    std::mem::size_of::<CompositorUniforms>() as u64
                ),
            },
            count: None,
        }],
    });

    let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Texture Layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let background_overlay_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Background Overlay Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Pipeline Layout"),
        bind_group_layouts: &[
            Some(&uniform_layout),
            Some(&texture_layout),
            Some(&texture_layout),
            Some(&background_overlay_layout),
        ],
        immediate_size: 0,
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        offset: 0,
                        shader_location: 0,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 8,
                        shader_location: 1,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                ],
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: OUTPUT_TEXTURE_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    let accumulate_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Accumulate Pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        offset: 0,
                        shader_location: 0,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 8,
                        shader_location: 1,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                ],
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_accumulate"),
            targets: &[Some(wgpu::ColorTargetState {
                format: ENCODED_OUTPUT_FORMAT,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Constant,
                        dst_factor: wgpu::BlendFactor::OneMinusConstant,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Constant,
                        dst_factor: wgpu::BlendFactor::OneMinusConstant,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    // Atlas texture bind group layout (tex + sampler) for the overlay pipeline.
    let atlas_texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Atlas Texture Layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let webcam_uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Webcam Uniform Layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });

    let overlay_shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Overlay Shader"),
        source: wgpu::ShaderSource::Wgsl(overlay_shader().into()),
    });
    let webcam_shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Webcam Overlay Shader"),
        source: wgpu::ShaderSource::Wgsl(webcam_shader().into()),
    });

    let overlay_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Overlay Pipeline Layout"),
        bind_group_layouts: &[Some(&atlas_texture_layout)],
        immediate_size: 0,
    });

    let overlay_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Overlay Pipeline"),
        layout: Some(&overlay_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &overlay_shader_module,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<OverlayVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        offset: 0,
                        shader_location: 0,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 8,
                        shader_location: 1,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 16,
                        shader_location: 2,
                        format: wgpu::VertexFormat::Float32,
                    },
                ],
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &overlay_shader_module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: ENCODED_OUTPUT_FORMAT,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let webcam_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Webcam Pipeline Layout"),
        bind_group_layouts: &[Some(&texture_layout), Some(&webcam_uniform_layout)],
        immediate_size: 0,
    });

    let webcam_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Webcam Overlay Pipeline"),
        layout: Some(&webcam_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &webcam_shader_module,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        offset: 0,
                        shader_location: 0,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 8,
                        shader_location: 1,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                ],
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &webcam_shader_module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: ENCODED_OUTPUT_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    scopes.finish("GPU compositor setup failed")?;
    if failed.load(Ordering::Acquire) {
        return Err("GPU device failed during compositor setup".to_string());
    }

    Ok(SharedGpuContext {
        failed,
        device,
        queue,
        pipeline,
        accumulate_pipeline,
        overlay_pipeline,
        webcam_pipeline,
        vertex_buffer,
        uniform_layout,
        texture_layout,
        background_overlay_layout,
        atlas_texture_layout,
        webcam_uniform_layout,
    })
}

pub(super) fn shared_gpu_context(
    cancel: Option<&AtomicBool>,
) -> Result<Arc<SharedGpuContext>, String> {
    SHARED_GPU_CONTEXT.get_or_initialize(
        cancel,
        std::time::Duration::from_secs(30),
        |context| !context.failed.load(Ordering::Acquire),
        create_shared_gpu_context,
    )
}

/// Builds the shared context off the critical path.
///
/// The first `create_render_pipeline` on the compositor shader costs 8-10s: it
/// is where the ~39KB uber-shader becomes HLSL, then DXC output, then a driver
/// pipeline state object. That cost is per process and the worker is not
/// retained between sessions, so without this every session paid it inside its
/// first export. Starting it as soon as the window is up overlaps it with the
/// user opening a project and editing. `get_or_init` makes a concurrent export
/// wait for this same initialisation rather than duplicate it. A failed or lost
/// device is retried when the next export requests a context.
pub(crate) fn prewarm_shared_gpu_context() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        if std::thread::Builder::new()
            .name("sgt-export-gpu-prewarm".to_string())
            .spawn(|| {
                let started = std::time::Instant::now();
                let outcome = match shared_gpu_context(None) {
                    Ok(_) => "ready".to_string(),
                    Err(error) => format!("failed: {error}"),
                };
                crate::log_info!(
                    "[Export][GPU] prewarm {outcome} in {}ms",
                    started.elapsed().as_millis()
                );
            })
            .is_err()
        {
            crate::log_info!("[Export][GPU] prewarm thread could not start");
        }
    });
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod prewarm_tests;
