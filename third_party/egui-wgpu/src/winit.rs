#![expect(clippy::missing_errors_doc)]
#![expect(clippy::unwrap_used)] // TODO(emilk): avoid unwraps
#![expect(unsafe_code)]

// SGT modification: recover a lost wgpu device in process while preserving the winit event loop,
// application state, windows, and background work. Live managed textures are shadowed in CPU RAM
// so all device-owned resources can be rebuilt without restarting the application.

use crate::{RenderState, SurfaceConfig, SurfaceErrorAction, WgpuConfiguration, renderer};
use crate::{RendererOptions, capture::CaptureState};
use core::num::NonZeroU32;
use egui::{Context, ViewportId, ViewportIdMap, ViewportIdSet};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

cfg_select! {
    all(target_os = "windows", feature = "windows-present-above-child-windows") => {
        mod topmost_visual;
        use topmost_visual::TopmostVisual;
    }
    _ => {
        /// Never made without the `windows-present-above-child-windows` feature.
        type TopmostVisual = ();
    }
}

const DEVICE_RECOVERY_RETRY_MAX: Duration = Duration::from_secs(2);

#[derive(Default)]
struct DeviceRecoverySignal {
    requested: AtomicBool,
    detail: Mutex<Option<String>>,
}

impl DeviceRecoverySignal {
    fn request(&self, detail: String) {
        if !self.requested.swap(true, Ordering::AcqRel) {
            *self
                .detail
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(detail);
        }
    }

    fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    fn detail(&self) -> Option<String> {
        self.detail
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

#[derive(Clone)]
struct ManagedTextureShadow {
    image: epaint::ImageData,
    options: epaint::textures::TextureOptions,
}

#[derive(Default)]
struct ManagedTextureCache {
    textures: ahash::HashMap<epaint::TextureId, ManagedTextureShadow>,
}

impl ManagedTextureCache {
    fn apply(&mut self, textures_delta: &epaint::textures::TexturesDelta) {
        for (id, deltas) in &textures_delta.set {
            for delta in deltas {
                self.apply_set(*id, delta);
            }
        }
        for id in &textures_delta.free {
            self.textures.remove(id);
        }
    }

    fn apply_set(&mut self, id: epaint::TextureId, delta: &epaint::ImageDelta) {
        let Some(pos) = delta.pos else {
            self.textures.insert(
                id,
                ManagedTextureShadow {
                    image: delta.image.clone(),
                    options: delta.options,
                },
            );
            return;
        };

        let Some(shadow) = self.textures.get_mut(&id) else {
            log::warn!("Ignoring partial update for untracked texture {id:?}");
            return;
        };

        match (&mut shadow.image, &delta.image) {
            (epaint::ImageData::Color(target), epaint::ImageData::Color(patch)) => {
                let target = Arc::make_mut(target);
                debug_assert!(pos[0] + patch.width() <= target.width());
                debug_assert!(pos[1] + patch.height() <= target.height());

                for patch_y in 0..patch.height() {
                    let target_start = (pos[1] + patch_y) * target.width() + pos[0];
                    let patch_start = patch_y * patch.width();
                    target.pixels_mut()[target_start..target_start + patch.width()]
                        .copy_from_slice(&patch.pixels()[patch_start..patch_start + patch.width()]);
                }
            }
        }
        shadow.options = delta.options;
    }

    fn full_deltas(&self) -> Vec<(epaint::TextureId, epaint::ImageDelta)> {
        self.textures
            .iter()
            .map(|(id, shadow)| {
                (
                    *id,
                    epaint::ImageDelta::full(shadow.image.clone(), shadow.options),
                )
            })
            .collect()
    }
}

fn is_device_loss_followup(detail: &str) -> bool {
    detail.contains("label is invalid")
        && (detail.contains("'egui") || detail.contains("'encoder'"))
}

struct SurfaceState {
    surface: wgpu::Surface<'static>,

    /// The visual that [`Self::surface`] presents into, with
    /// `WgpuConfiguration::present_above_child_windows`.
    ///
    /// Declared after [`Self::surface`], so that it is dropped after it.
    topmost_visual: Option<TopmostVisual>,

    transparent: bool,
    alpha_mode: wgpu::CompositeAlphaMode,
    width: u32,
    height: u32,
    surface_width: u32,
    surface_height: u32,
    fixed_surface_capacity: bool,
    surface_configured: bool,
    pending_resize: Option<(NonZeroU32, NonZeroU32)>,
    #[cfg(target_os = "windows")]
    presented_background: Option<[u32; 4]>,
    resizing: bool,

    /// See [`Painter::set_present_with_transaction`].
    present_with_transaction: bool,

    needs_reconfigure: bool,
    needs_recreate: bool,
}

#[cfg(target_os = "windows")]
fn set_dx12_surface_background(surface: &wgpu::Surface<'static>, clear_color: [f32; 4]) -> bool {
    let Some(surface) = (unsafe { surface.as_hal::<wgpu::hal::api::Dx12>() }) else {
        return true;
    };
    let Some(swap_chain) = surface.swap_chain() else {
        return false;
    };
    let background = windows::Win32::Graphics::Dxgi::DXGI_RGBA {
        r: clear_color[0],
        g: clear_color[1],
        b: clear_color[2],
        a: clear_color[3],
    };

    if let Err(err) = unsafe { swap_chain.SetBackgroundColor(&raw const background) } {
        log::warn!("Failed to set the DXGI surface background color: {err}");
    }
    true
}

#[cfg(target_os = "windows")]
fn uses_dx12_window_composition(surface: &wgpu::Surface<'static>) -> bool {
    unsafe { surface.as_hal::<wgpu::hal::api::Dx12>() }
        .is_some_and(|surface| surface.uses_window_composition_visual())
}

#[cfg(not(target_os = "windows"))]
fn uses_dx12_window_composition(_surface: &wgpu::Surface<'static>) -> bool {
    false
}

#[cfg(target_os = "windows")]
fn set_dx12_window_composition_clip(surface: &wgpu::Surface<'static>, width: u32, height: u32) {
    let Some(surface) = (unsafe { surface.as_hal::<wgpu::hal::api::Dx12>() }) else {
        return;
    };
    if let Err(err) = surface.set_window_composition_clip(width, height) {
        log::warn!("Failed to update DirectComposition resize clip: {err:?}");
    }
}

#[cfg(not(target_os = "windows"))]
fn set_dx12_window_composition_clip(_surface: &wgpu::Surface<'static>, _width: u32, _height: u32) {}

fn reserved_surface_extent(current: u32, requested: u32, monitor: u32, limit: u32) -> u32 {
    let required = requested.max(monitor);
    if required <= current {
        current
    } else {
        required.max(current.saturating_add(current / 2)).min(limit)
    }
}

impl SurfaceState {
    /// Makes a Metal surface present in the current Core Animation transaction, or not.
    ///
    /// Does nothing for other surfaces.
    fn update_present_with_transaction(&self) {
        cfg_select! {
            all(target_os = "macos", feature = "macos-window-resize-jitter-fix") => {
                // Resizing is a bit tricky on macOS.
                // It requires enabling ["present_with_transaction"](https://developer.apple.com/documentation/quartzcore/cametallayer/presentswithtransaction)
                // flag to avoid jittering during the resize. Even though resize jittering on macOS
                // is common across rendering backends, the solution for wgpu/metal is known.
                //
                // See https://github.com/emilk/egui/issues/903
                // SAFETY: `as_hal::<Metal>()` returns `None` unless this surface is backed by
                // wgpu's Metal backend.
                if let Some(hal_surface) = unsafe { self.surface.as_hal::<wgpu::hal::api::Metal>() }
                {
                    hal_surface
                        .render_layer()
                        .lock()
                        .setPresentsWithTransaction(self.resizing || self.present_with_transaction);
                }
            }
            _ => {
                _ = self;
            }
        }
    }

    /// Shows the swap chain of a surface that presents above the child windows, once
    /// configuring the surface has created it.
    ///
    /// Does nothing for other surfaces.
    fn commit_topmost_visual(&self) {
        cfg_select! {
            all(target_os = "windows", feature = "windows-present-above-child-windows") => {
                if let Some(topmost_visual) = &self.topmost_visual
                    && let Err(err) = topmost_visual.commit()
                {
                    log::error!("Failed to show egui above the child windows of its window: {err}");
                }
            }
            _ => {
                _ = self;
            }
        }
    }
}

/// Waits for screenshot readbacks on its own thread, so painting never blocks on the GPU.
///
/// wgpu only runs a readback callback when something polls the device.
/// Without this thread, that only happens on the next frame's submit.
/// A hidden window may never paint that frame, so its screenshot would never arrive.
///
/// Not on wasm: there is no thread there, and the browser runs the callbacks by itself.
#[cfg(not(target_arch = "wasm32"))]
struct ReadbackWaiter {
    submissions: std::sync::mpsc::Sender<wgpu::SubmissionIndex>,
}

#[cfg(not(target_arch = "wasm32"))]
impl ReadbackWaiter {
    fn new(device: wgpu::Device) -> std::io::Result<Self> {
        let (submissions, rx) = std::sync::mpsc::channel::<wgpu::SubmissionIndex>();
        std::thread::Builder::new()
            .name("egui_wgpu_readback".to_owned())
            .spawn(move || {
                // The thread ends when the painter, and with it the sender, is dropped.
                while let Ok(submission) = rx.recv() {
                    wait_for_readback(&device, submission);
                }
            })?;
        Ok(Self { submissions })
    }
}

/// Blocks until the GPU is done with `submission`, and runs its readback callbacks.
#[cfg(not(target_arch = "wasm32"))]
fn wait_for_readback(device: &wgpu::Device, submission: wgpu::SubmissionIndex) {
    profiling::function_scope!();
    if let Err(err) = device.poll(wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: None,
    }) {
        log::warn!("Failed to wait for the screenshot readback: {err}");
    }
}

/// Everything you need to paint egui with [`wgpu`] on [`winit`].
///
/// Alternatively you can use [`crate::Renderer`] directly.
///
/// NOTE: all egui viewports share the same painter.
pub struct Painter {
    context: Context,
    config: WgpuConfiguration,
    options: RendererOptions,
    support_transparent_backbuffer: bool,
    screen_capture_state: Option<CaptureState>,

    /// Started on the first screenshot.
    #[cfg(not(target_arch = "wasm32"))]
    readback_waiter: Option<ReadbackWaiter>,

    instance: wgpu::Instance,
    render_state: Option<RenderState>,
    device_recovery: Arc<DeviceRecoverySignal>,
    device_recovery_failures: u32,
    next_device_recovery_attempt: Option<web_time::Instant>,
    managed_textures: ManagedTextureCache,

    // Per viewport/window:
    window_targets: ViewportIdMap<Arc<winit::window::Window>>,
    depth_texture_view: ViewportIdMap<wgpu::TextureView>,
    msaa_texture_view: ViewportIdMap<wgpu::TextureView>,
    surfaces: ViewportIdMap<SurfaceState>,
}

// Compile-time check that `Painter` is `Send + Sync`.
// The Windows-only `TopmostVisual` can easily break this, so check it on Windows too.
#[cfg(not(target_arch = "wasm32"))]
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Painter>();
};

impl Painter {
    /// Manages [`wgpu`] state, including surface state, required to render egui.
    ///
    /// Only the [`wgpu::Instance`] is initialized here. Device selection and the initialization
    /// of render + surface state is deferred until the painter is given its first window target
    /// via [`set_window()`](Self::set_window). (Ensuring that a device that's compatible with the
    /// native window is chosen)
    ///
    /// Before calling [`paint_and_update_textures()`](Self::paint_and_update_textures) a
    /// [`wgpu::Surface`] must be initialized (and corresponding render state) by calling
    /// [`set_window()`](Self::set_window) once you have
    /// a [`winit::window::Window`] with a valid `.raw_window_handle()`
    /// associated.
    pub async fn new(
        context: Context,
        config: WgpuConfiguration,
        support_transparent_backbuffer: bool,
        options: RendererOptions,
    ) -> Self {
        let instance = config.wgpu_setup.new_instance().await;

        Self {
            context,
            config,
            options,
            support_transparent_backbuffer,
            screen_capture_state: None,
            #[cfg(not(target_arch = "wasm32"))]
            readback_waiter: None,

            instance,
            render_state: None,
            device_recovery: Arc::default(),
            device_recovery_failures: 0,
            next_device_recovery_attempt: None,
            managed_textures: ManagedTextureCache::default(),

            window_targets: Default::default(),
            depth_texture_view: Default::default(),
            surfaces: Default::default(),
            msaa_texture_view: Default::default(),
        }
    }

    /// Get the [`RenderState`].
    ///
    /// Will return [`None`] if the render state has not been initialized yet.
    pub fn render_state(&self) -> Option<RenderState> {
        self.render_state.clone()
    }

    fn device_recovery_signal(
        context: &Context,
        device: &wgpu::Device,
        report: Arc<dyn Fn(&str) + Send + Sync>,
    ) -> Arc<DeviceRecoverySignal> {
        let signal = Arc::new(DeviceRecoverySignal::default());

        let lost_signal = Arc::clone(&signal);
        let lost_context = context.clone();
        let lost_report = Arc::clone(&report);
        device.set_device_lost_callback(move |reason, message| {
            let detail = format!("device lost: reason={reason:?} message={message:?}");
            lost_signal.request(detail.clone());
            lost_report(&detail);
            lost_context.request_repaint();
        });

        let error_signal = Arc::clone(&signal);
        let error_context = context.clone();
        let error_report = report;
        device.on_uncaptured_error(Arc::new(move |error| {
            let detail = error.to_string();
            if error_signal.is_requested() || is_device_loss_followup(&detail) {
                let detail = format!("device-loss follow-up: {detail}");
                error_signal.request(detail.clone());
                error_report(&detail);
                error_context.request_repaint();
            } else {
                log::error!("Uncaptured wgpu error: {detail}");
                panic!("wgpu uncaptured error: {detail}");
            }
        }));

        signal
    }

    async fn recover_device(&mut self) -> Result<(), crate::WgpuError> {
        profiling::scope!("Painter::recover_device");

        let targets = self
            .window_targets
            .iter()
            .map(|(viewport_id, window)| {
                let size = self.surfaces.get(viewport_id).map_or_else(
                    || window.inner_size(),
                    |surface| winit::dpi::PhysicalSize::new(surface.width, surface.height),
                );
                let resizing = self
                    .surfaces
                    .get(viewport_id)
                    .is_some_and(|surface| surface.resizing);
                (*viewport_id, Arc::clone(window), size, resizing)
            })
            .collect::<Vec<_>>();

        if targets.is_empty() {
            return Err(crate::WgpuError::DeviceRecovery(
                "no owned windows are available for surface recreation".to_owned(),
            ));
        }

        // Every resource created from the old device is unusable. Keep CPU application state and
        // window handles, but drop the complete GPU resource graph before requesting a new device.
        self.screen_capture_state = None;
        self.depth_texture_view.clear();
        self.msaa_texture_view.clear();
        self.surfaces.clear();
        self.render_state = None;

        for (viewport_id, window, size, resizing) in &targets {
            let (surface, topmost_visual) = self.create_surface(Arc::clone(window))?;
            self.add_surface(surface, topmost_visual, *viewport_id, *size)
                .await?;
            if let Some(surface) = self.surfaces.get_mut(viewport_id) {
                surface.resizing = *resizing;
            }
        }

        if self.device_recovery.is_requested() {
            return Err(crate::WgpuError::DeviceRecovery(
                self.device_recovery
                    .detail()
                    .unwrap_or_else(|| "replacement device was immediately lost".to_owned()),
            ));
        }

        let full_textures = self.managed_textures.full_deltas();
        let render_state = self.render_state.as_ref().ok_or_else(|| {
            crate::WgpuError::DeviceRecovery("replacement render state was not created".to_owned())
        })?;
        {
            let mut renderer = render_state.renderer.write();
            for (id, delta) in &full_textures {
                renderer.update_texture(&render_state.device, &render_state.queue, *id, delta);
                if self.device_recovery.is_requested() {
                    return Err(crate::WgpuError::DeviceRecovery(
                        self.device_recovery.detail().unwrap_or_else(|| {
                            "replacement device failed while restoring textures".to_owned()
                        }),
                    ));
                }
            }
        }

        for (viewport_id, ..) in targets {
            self.context.request_repaint_of(viewport_id);
        }
        Ok(())
    }

    fn recover_device_if_needed(&mut self) -> bool {
        if !self.device_recovery.is_requested() {
            return false;
        }

        let now = web_time::Instant::now();
        if let Some(retry_at) = self.next_device_recovery_attempt
            && now < retry_at
        {
            self.context.request_repaint_after(retry_at - now);
            return true;
        }

        let detail = self
            .device_recovery
            .detail()
            .unwrap_or_else(|| "unspecified device failure".to_owned());
        log::warn!("Recovering lost wgpu device in process: {detail}");
        (self.config.on_device_recovery)(&format!("starting in-process recovery: {detail}"));

        match pollster::block_on(self.recover_device()) {
            Ok(()) => {
                self.device_recovery_failures = 0;
                self.next_device_recovery_attempt = None;
                log::info!("Recovered wgpu device and restored managed textures");
                (self.config.on_device_recovery)(
                    "recovered device, surfaces, renderer, and managed textures",
                );
                self.context.request_repaint();
            }
            Err(error) => {
                self.device_recovery_failures = self.device_recovery_failures.saturating_add(1);
                let multiplier = 1_u32 << self.device_recovery_failures.min(4);
                let retry_delay = Duration::from_millis(125 * u64::from(multiplier))
                    .min(DEVICE_RECOVERY_RETRY_MAX);
                self.next_device_recovery_attempt = Some(now + retry_delay);
                self.device_recovery
                    .request(format!("recovery attempt failed: {error}"));
                log::error!(
                    "Wgpu device recovery attempt {} failed: {error}; retrying in {retry_delay:?}",
                    self.device_recovery_failures
                );
                (self.config.on_device_recovery)(&format!(
                    "recovery attempt {} failed: {error}; retrying in {retry_delay:?}",
                    self.device_recovery_failures
                ));
                self.context.request_repaint_after(retry_delay);
            }
        }

        true
    }

    /// The surface configuration (present mode, frame latency) the surfaces are configured with.
    pub fn surface_config(&self) -> SurfaceConfig {
        self.config.surface
    }

    /// Change the surface configuration (present mode, frame latency) at runtime.
    ///
    /// All surfaces are reconfigured before the next paint.
    ///
    /// This is cheap to call every frame.
    pub fn set_surface_config(&mut self, surface_config: SurfaceConfig) {
        if self.config.surface == surface_config {
            return;
        }

        self.config.surface = surface_config;

        #[expect(clippy::iter_over_hash_type)]
        for surface in self.surfaces.values_mut() {
            surface.needs_reconfigure = true;
        }
    }

    /// Makes the surface of `viewport_id` keep its alpha, or makes it opaque again.
    ///
    /// A surface that keeps its alpha shows what is behind it where egui paints nothing or
    /// clears it. That is the window's background, or a view below egui's surface,
    /// e.g. an [`egui::EmbeddedView`] with [`egui::EmbeddedViewPlacement::Below`].
    ///
    /// Each surface starts out with the `support_transparent_backbuffer` passed to [`Self::new`].
    /// A surface that presents above the child windows always keeps its alpha, see
    /// `WgpuConfiguration::present_above_child_windows`.
    /// Call this after [`Self::set_window`] for the viewport, since it does nothing for a
    /// viewport that has no surface yet.
    ///
    /// The surface is reconfigured before the next paint.
    ///
    /// This is cheap to call every frame.
    pub fn set_transparent(&mut self, viewport_id: ViewportId, transparent: bool) {
        let Some(render_state) = &self.render_state else {
            return;
        };
        let Some(surface) = self.surfaces.get_mut(&viewport_id) else {
            return;
        };
        // The child windows only show through a surface with alpha.
        // DX12 can't change the alpha mode later anyway.
        let transparent = transparent || surface.topmost_visual.is_some();
        if surface.transparent == transparent {
            return;
        }

        surface.transparent = transparent;
        surface.alpha_mode = Self::alpha_mode(&surface.surface, render_state, transparent);
        surface.needs_reconfigure = true;
    }

    /// Presents the frames of `viewport_id` together with the changes to the native views of
    /// its window, or stops doing so.
    ///
    /// Use this when a native view must move in step with what egui paints, e.g. an
    /// [`egui::EmbeddedView`]. Otherwise the frame can appear after the view has moved.
    ///
    /// On macOS with Metal, this sets
    /// [`presentsWithTransaction`](https://developer.apple.com/documentation/quartzcore/cametallayer/presentswithtransaction),
    /// and requires the `macos-window-resize-jitter-fix` feature. It adds a frame of latency.
    /// It does nothing on other platforms.
    ///
    /// Call this after [`Self::set_window`] for the viewport, since it does nothing for a
    /// viewport that has no surface yet.
    ///
    /// The surface is reconfigured before the next paint.
    ///
    /// This is cheap to call every frame.
    pub fn set_present_with_transaction(
        &mut self,
        viewport_id: ViewportId,
        present_with_transaction: bool,
    ) {
        let Some(surface) = self.surfaces.get_mut(&viewport_id) else {
            return;
        };
        if surface.present_with_transaction == present_with_transaction {
            return;
        }

        surface.present_with_transaction = present_with_transaction;
        surface.update_present_with_transaction();
        surface.needs_reconfigure = true;
    }

    /// The alpha mode for `surface`. If `transparent`, it is one that keeps the alpha, if the
    /// surface supports one.
    fn alpha_mode(
        surface: &wgpu::Surface<'static>,
        render_state: &RenderState,
        transparent: bool,
    ) -> wgpu::CompositeAlphaMode {
        if !transparent {
            return wgpu::CompositeAlphaMode::Auto;
        }
        let supported_alpha_modes = surface.get_capabilities(&render_state.adapter).alpha_modes;
        // Prefer pre multiplied over post multiplied!
        if supported_alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else if supported_alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
            wgpu::CompositeAlphaMode::PostMultiplied
        } else {
            log::warn!(
                "A transparent surface was requested, but the active wgpu surface does not support a `CompositeAlphaMode` with transparency."
            );
            wgpu::CompositeAlphaMode::Auto
        }
    }

    fn configure_surface(
        surface_state: &mut SurfaceState,
        render_state: &RenderState,
        config: &SurfaceConfig,
    ) {
        profiling::function_scope!();

        let SurfaceConfig {
            present_mode,
            desired_maximum_frame_latency,
        } = *config;

        // Transaction presentation can hold a drawable until the transaction commits. Keep the
        // configured low-latency path normally, but use three Metal drawables while presenting
        // with a transaction. Otherwise the frame rate drops to a fraction.
        #[cfg(all(target_os = "macos", feature = "macos-window-resize-jitter-fix"))]
        let desired_maximum_frame_latency =
            if surface_state.resizing || surface_state.present_with_transaction {
                Some(desired_maximum_frame_latency.unwrap_or(2).max(2))
            } else {
                desired_maximum_frame_latency
            };

        let width = surface_state.surface_width;
        let height = surface_state.surface_height;

        let mut surf_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: render_state.target_format,
            present_mode,
            alpha_mode: surface_state.alpha_mode,
            view_formats: vec![render_state.target_format],
            ..surface_state
                .surface
                .get_default_config(&render_state.adapter, width, height)
                .expect("The surface isn't supported by this adapter")
        };

        if let Some(desired_maximum_frame_latency) = desired_maximum_frame_latency {
            surf_config.desired_maximum_frame_latency = desired_maximum_frame_latency;
        }

        surface_state
            .surface
            .configure(&render_state.device, &surf_config);
        surface_state.surface_configured = true;
        #[cfg(target_os = "windows")]
        {
            surface_state.presented_background = None;
        }
        surface_state.commit_topmost_visual();
    }

    /// Drop the existing [`wgpu::Surface`] for `viewport_id` and create a fresh one for the
    /// given window via [`wgpu::Instance::create_surface`], then configure it.
    ///
    /// Used to recover from [`wgpu::CurrentSurfaceTexture::Lost`], where reconfiguring the
    /// existing surface object cannot recover.
    fn recreate_surface(
        &mut self,
        viewport_id: ViewportId,
        window: &Arc<winit::window::Window>,
    ) -> Result<(), crate::WgpuError> {
        profiling::function_scope!();

        let Some(old_state) = self.surfaces.remove(&viewport_id) else {
            return Ok(());
        };
        let SurfaceState {
            width,
            height,
            resizing,
            transparent,
            present_with_transaction,
            ..
        } = old_state;
        // Drop the old surface before creating the new one, because some backends allow only
        // one surface per window. For example, DirectComposition allows only one target per
        // window.
        drop(old_state);

        let (surface, topmost_visual) = self.create_surface(Arc::clone(window))?;
        self.install_surface(
            surface,
            topmost_visual,
            viewport_id,
            width,
            height,
            resizing,
            transparent,
        );
        self.set_present_with_transaction(viewport_id, present_with_transaction);
        Ok(())
    }

    /// Creates the surface of `window`, and the visual it presents into if it presents above
    /// the child windows.
    fn create_surface(
        &self,
        window: Arc<winit::window::Window>,
    ) -> Result<(wgpu::Surface<'static>, Option<TopmostVisual>), crate::WgpuError> {
        if let Some((surface, topmost_visual)) = self.create_topmost_surface(&window) {
            Ok((surface, Some(topmost_visual)))
        } else {
            Ok((self.instance.create_surface(window)?, None))
        }
    }

    /// Creates a surface of `window` that presents above the child windows of the window, if
    /// `WgpuConfiguration::present_above_child_windows` asks for it.
    ///
    /// Returns `None` if it doesn't, or if egui can't present that way. Then the caller creates
    /// a normal surface.
    fn create_topmost_surface(
        &self,
        window: &winit::window::Window,
    ) -> Option<(wgpu::Surface<'static>, TopmostVisual)> {
        cfg_select! {
            all(target_os = "windows", feature = "windows-present-above-child-windows") => {
                if !self.config.present_above_child_windows {
                    return None;
                }
                // With `WgpuSetup::CreateNew`, the first surface decides the adapter, which then
                // supports it.
                let adapter = match (&self.render_state, &self.config.wgpu_setup) {
                    (Some(render_state), _) => Some(&render_state.adapter),
                    (None, crate::WgpuSetup::Existing(existing)) => Some(&existing.adapter),
                    (None, crate::WgpuSetup::CreateNew(_)) => None,
                };
                match TopmostVisual::create_surface(&self.instance, adapter, window) {
                    Ok(surface_and_visual) => Some(surface_and_visual),
                    Err(err) => {
                        log::warn!(
                            "Can't present egui above the child windows of its window, so they \
                             cover egui: {err}"
                        );
                        None
                    }
                }
            }
            _ => {
                _ = (self, window);
                None
            }
        }
    }

    /// Updates (or clears) the [`winit::window::Window`] associated with the [`Painter`]
    ///
    /// This creates a [`wgpu::Surface`] for the given Window (as well as initializing render
    /// state if needed) that is used for egui rendering.
    ///
    /// This must be called before trying to render via
    /// [`paint_and_update_textures`](Self::paint_and_update_textures)
    ///
    /// # Portability
    ///
    /// _In particular it's important to note that on Android a it's only possible to create
    /// a window surface between `Resumed` and `Paused` lifecycle events, and Winit will panic on
    /// attempts to query the raw window handle while paused._
    ///
    /// On Android [`set_window`](Self::set_window) should be called with `Some(window)` for each
    /// `Resumed` event and `None` for each `Paused` event. Currently, on all other platforms
    /// [`set_window`](Self::set_window) may be called with `Some(window)` as soon as you have a
    /// valid [`winit::window::Window`].
    ///
    /// # Errors
    /// If the provided wgpu configuration does not match an available device.
    pub async fn set_window(
        &mut self,
        viewport_id: ViewportId,
        window: Option<Arc<winit::window::Window>>,
    ) -> Result<(), crate::WgpuError> {
        profiling::scope!("Painter::set_window"); // profile_function gives bad names for async functions

        if let Some(window) = window {
            self.window_targets.insert(viewport_id, Arc::clone(&window));
            if !self.surfaces.contains_key(&viewport_id) {
                self.add_window_surface(viewport_id, &window, |instance| {
                    Ok(instance.create_surface(Arc::clone(&window))?)
                })
                .await?;
            }
        } else {
            log::warn!("No window - clearing all surfaces");
            self.surfaces.clear();
            self.window_targets.clear();
        }
        Ok(())
    }

    /// Updates (or clears) the [`winit::window::Window`] associated with the [`Painter`] without taking ownership of the window.
    ///
    /// Like [`set_window`](Self::set_window) except:
    ///
    /// # Safety
    /// The user is responsible for ensuring that the window is alive for as long as it is set.
    pub async unsafe fn set_window_unsafe(
        &mut self,
        viewport_id: ViewportId,
        window: Option<&winit::window::Window>,
    ) -> Result<(), crate::WgpuError> {
        profiling::scope!("Painter::set_window_unsafe"); // profile_function gives bad names for async functions

        if let Some(window) = window {
            self.window_targets.remove(&viewport_id);
            if !self.surfaces.contains_key(&viewport_id) {
                self.add_window_surface(viewport_id, window, |instance| {
                    // SAFETY: The caller keeps `window` alive while it is set.
                    Ok(unsafe {
                        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::from_window(
                            &window,
                        )?)?
                    })
                })
                .await?;
            }
        } else {
            log::warn!("No window - clearing all surfaces");
            self.surfaces.clear();
            self.window_targets.clear();
        }
        Ok(())
    }

    /// Creates a surface for `window` and adds it as the surface of `viewport_id`.
    ///
    /// It presents above the child windows if the config asks for it. If no adapter can render
    /// to that surface, it uses `create_normal_surface` instead.
    async fn add_window_surface(
        &mut self,
        viewport_id: ViewportId,
        window: &winit::window::Window,
        create_normal_surface: impl FnOnce(
            &wgpu::Instance,
        ) -> Result<wgpu::Surface<'static>, crate::WgpuError>,
    ) -> Result<(), crate::WgpuError> {
        let size = surface_size(window);
        if let Some((surface, topmost_visual)) = self.create_topmost_surface(window) {
            // This only fails while picking the adapter, before anything is installed.
            // So we can try again with a normal surface.
            match self
                .add_surface(surface, Some(topmost_visual), viewport_id, size)
                .await
            {
                Ok(()) => return Ok(()),
                Err(err) => log::warn!(
                    "No wgpu adapter can present egui above the child windows of its window, \
                     so they cover egui: {err}"
                ),
            }
        }
        let surface = create_normal_surface(&self.instance)?;
        self.add_surface(surface, None, viewport_id, size).await
    }

    async fn add_surface(
        &mut self,
        surface: wgpu::Surface<'static>,
        topmost_visual: Option<TopmostVisual>,
        viewport_id: ViewportId,
        size: winit::dpi::PhysicalSize<u32>,
    ) -> Result<(), crate::WgpuError> {
        if self.render_state.is_none() {
            let render_state =
                RenderState::create(&self.config, &self.instance, Some(&surface), self.options)
                    .await?;
            self.device_recovery = Self::device_recovery_signal(
                &self.context,
                &render_state.device,
                Arc::clone(&self.config.on_device_recovery),
            );
            self.render_state = Some(render_state);
        }
        self.install_surface(
            surface,
            topmost_visual,
            viewport_id,
            size.width,
            size.height,
            false,
            self.support_transparent_backbuffer,
        );
        Ok(())
    }

    /// Inserts a freshly created surface into [`Self::surfaces`] and configures it.
    ///
    /// Render state must already be initialised before calling this.
    // NOTE: The same assumption is already required by `resize_and_generate_depth_texture_view_and_msaa_view`.
    #[expect(clippy::too_many_arguments)]
    fn install_surface(
        &mut self,
        surface: wgpu::Surface<'static>,
        topmost_visual: Option<TopmostVisual>,
        viewport_id: ViewportId,
        width: u32,
        height: u32,
        resizing: bool,
        transparent: bool,
    ) {
        // The child windows below a topmost visual only show through a surface with alpha.
        // `recreate_surface` can get a topmost visual where the old surface had none.
        let transparent = transparent || topmost_visual.is_some();
        let alpha_mode = {
            // Panic: We use the same failure mode as `resize_and_generate_depth_texture_view_and_msaa_view`
            let render_state = self
                .render_state
                .as_ref()
                .expect("install_surface called before render_state initialization");
            Self::alpha_mode(&surface, render_state, transparent)
        };
        let fixed_surface_capacity = uses_dx12_window_composition(&surface);
        let max_surface_dimension = self
            .render_state
            .as_ref()
            .unwrap()
            .device
            .limits()
            .max_texture_dimension_2d;
        let monitor_size = self
            .window_targets
            .get(&viewport_id)
            .and_then(|window| window.current_monitor())
            .map(|monitor| monitor.size());
        let surface_width = if fixed_surface_capacity {
            reserved_surface_extent(
                0,
                width,
                monitor_size.map_or(3_840, |size| size.width),
                max_surface_dimension,
            )
        } else {
            width
        };
        let surface_height = if fixed_surface_capacity {
            reserved_surface_extent(
                0,
                height,
                monitor_size.map_or(2_160, |size| size.height),
                max_surface_dimension,
            )
        } else {
            height
        };

        self.surfaces.insert(
            viewport_id,
            SurfaceState {
                surface,
                topmost_visual,
                transparent,
                width,
                height,
                surface_width,
                surface_height,
                fixed_surface_capacity,
                surface_configured: false,
                alpha_mode,
                pending_resize: None,
                #[cfg(target_os = "windows")]
                presented_background: None,
                resizing,
                present_with_transaction: false,
                needs_reconfigure: false,
                needs_recreate: false,
            },
        );
        let Some(width) = NonZeroU32::new(width) else {
            log::debug!("The window width was zero; skipping generate textures");
            return;
        };
        let Some(height) = NonZeroU32::new(height) else {
            log::debug!("The window height was zero; skipping generate textures");
            return;
        };
        self.resize_and_generate_depth_texture_view_and_msaa_view(viewport_id, width, height);
    }

    /// Returns the maximum texture dimension supported if known
    ///
    /// This API will only return a known dimension after `set_window()` has been called
    /// at least once, since the underlying device and render state are initialized lazily
    /// once we have a window (that may determine the choice of adapter/device).
    pub fn max_texture_side(&self) -> Option<usize> {
        self.render_state
            .as_ref()
            .map(|rs| rs.device.limits().max_texture_dimension_2d as usize)
    }

    fn resize_and_generate_depth_texture_view_and_msaa_view(
        &mut self,
        viewport_id: ViewportId,
        width_in_pixels: NonZeroU32,
        height_in_pixels: NonZeroU32,
    ) {
        profiling::function_scope!();

        let width = width_in_pixels.get();
        let height = height_in_pixels.get();

        let render_state = self.render_state.as_ref().unwrap();
        let monitor_size = self
            .window_targets
            .get(&viewport_id)
            .and_then(|window| window.current_monitor())
            .map(|monitor| monitor.size());
        let surface_state = self.surfaces.get_mut(&viewport_id).unwrap();

        surface_state.width = width;
        surface_state.height = height;

        let old_surface_width = surface_state.surface_width;
        let old_surface_height = surface_state.surface_height;
        if surface_state.fixed_surface_capacity {
            let limit = render_state.device.limits().max_texture_dimension_2d;
            surface_state.surface_width = reserved_surface_extent(
                old_surface_width,
                width,
                monitor_size.map_or(old_surface_width, |size| size.width),
                limit,
            );
            surface_state.surface_height = reserved_surface_extent(
                old_surface_height,
                height,
                monitor_size.map_or(old_surface_height, |size| size.height),
                limit,
            );
        } else {
            surface_state.surface_width = width;
            surface_state.surface_height = height;
        }

        let capacity_changed = surface_state.surface_width != old_surface_width
            || surface_state.surface_height != old_surface_height;
        if !capacity_changed && surface_state.surface_configured {
            set_dx12_window_composition_clip(&surface_state.surface, width, height);
            return;
        }

        Self::configure_surface(surface_state, render_state, &self.config.surface);

        let surface_width = surface_state.surface_width;
        let surface_height = surface_state.surface_height;
        set_dx12_window_composition_clip(&surface_state.surface, width, height);

        if let Some(depth_format) = self.options.depth_stencil_format {
            self.depth_texture_view.insert(
                viewport_id,
                render_state
                    .device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("egui_depth_texture"),
                        size: wgpu::Extent3d {
                            width: surface_width,
                            height: surface_height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: self.options.msaa_samples.max(1),
                        dimension: wgpu::TextureDimension::D2,
                        format: depth_format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[depth_format],
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default()),
            );
        }

        if let Some(render_state) = (self.options.msaa_samples > 1)
            .then_some(self.render_state.as_ref())
            .flatten()
        {
            let texture_format = render_state.target_format;
            self.msaa_texture_view.insert(
                viewport_id,
                render_state
                    .device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("egui_msaa_texture"),
                        size: wgpu::Extent3d {
                            width: surface_width,
                            height: surface_height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: self.options.msaa_samples.max(1),
                        dimension: wgpu::TextureDimension::D2,
                        format: texture_format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[texture_format],
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default()),
            );
        }
    }

    /// Handles changes of the resizing state.
    ///
    /// Should be called prior to the first [`Painter::on_window_resized`] call and after the last in
    /// the chain. Used to apply platform-specific logic, e.g. OSX Metal window resize jitter fix.
    pub fn on_window_resize_state_change(&mut self, viewport_id: ViewportId, resizing: bool) {
        profiling::function_scope!();

        let Some(state) = self.surfaces.get_mut(&viewport_id) else {
            return;
        };
        if state.resizing == resizing {
            if resizing {
                log::debug!(
                    "Painter::on_window_resize_state_change() redundant call while resizing"
                );
            } else {
                log::debug!(
                    "Painter::on_window_resize_state_change() redundant call after resizing"
                );
            }
            return;
        }

        // Set before reconfiguring so macOS live resize uses the temporary latency bump above.
        state.resizing = resizing;
        state.update_present_with_transaction();

        #[cfg(all(target_os = "macos", feature = "macos-window-resize-jitter-fix"))]
        if let Some(render_state) = &self.render_state {
            Self::configure_surface(state, render_state, &self.config.surface);
        }
    }

    pub fn on_window_resized(
        &mut self,
        viewport_id: ViewportId,
        width_in_pixels: NonZeroU32,
        height_in_pixels: NonZeroU32,
    ) {
        profiling::function_scope!();

        if let Some(surface_state) = self.surfaces.get_mut(&viewport_id) {
            // WM_SIZE can arrive much faster than frames can be presented. Configuring the
            // surface here would synchronously resize DXGI buffers for sizes that are never
            // drawn. Retain only the newest size and apply it immediately before painting.
            surface_state.pending_resize = Some((width_in_pixels, height_in_pixels));
        } else {
            log::warn!(
                "Ignoring window resize notification with no surface created via Painter::set_window()"
            );
        }
    }

    /// Returns two things:
    ///
    /// The approximate number of seconds spent on vsync-waiting (if any),
    /// and the captures captured screenshot if it was requested.
    ///
    /// If `capture_data` isn't empty, a screenshot will be captured.
    /// Its callbacks run once the GPU is done with the frame, usually on a background thread.
    #[expect(clippy::too_many_arguments)]
    pub fn paint_and_update_textures(
        &mut self,
        viewport_id: ViewportId,
        pixels_per_point: f32,
        clear_color: [f32; 4],
        clipped_primitives: &[epaint::ClippedPrimitive],
        textures_delta: &mut epaint::textures::TexturesDelta,
        capture_data: Vec<egui::ScreenshotCallback>,
        window: &Arc<winit::window::Window>,
    ) -> f32 {
        profiling::function_scope!();

        // Keep a CPU reconstruction of all live egui-managed textures. A replacement device
        // cannot use any texture created by the lost device, and egui otherwise sends only the
        // incremental changes made during the current frame.
        self.managed_textures.apply(textures_delta);

        // Rebuild only the GPU side of the painter. The winit event loop, application object,
        // background services, and native windows remain alive throughout this operation.
        if self.recover_device_if_needed() {
            return 0.0;
        }

        /// Guard to ensure that commands are always submitted to the renderer queue
        /// so that calls to [`write_buffer()`](https://docs.rs/wgpu/latest/wgpu/struct.Queue.html#method.write_buffer)
        /// are completed even if we take a codepath which doesn't submit commands and avoids
        /// internal buffers growing indefinitely.
        ///
        /// This may happen, for example, if no output frame is resolved.
        /// See <https://github.com/emilk/egui/pull/7928> for full context.
        struct RendererQueueGuard<'q> {
            queue: &'q wgpu::Queue,
            commands_submitted: bool,
        }

        impl Drop for RendererQueueGuard<'_> {
            fn drop(&mut self) {
                // Only submit an empty command buffer array if no commands were
                // explicitly submitted.
                if !self.commands_submitted {
                    self.queue.submit([]);
                }
            }
        }

        let capture = !capture_data.is_empty();
        let mut vsync_sec = 0.0;

        // If the previous frame produced `CurrentSurfaceTexture::Lost`, the action match
        // below set `needs_recreate`. Recreate the surface now, before re-borrowing
        // `self.render_state` / `self.surfaces` for the rest of the paint.
        if self
            .surfaces
            .get(&viewport_id)
            .is_some_and(|s| s.needs_recreate)
            && let Err(err) = self.recreate_surface(viewport_id, window)
        {
            log::error!("Failed to recreate surface for {viewport_id:?}: {err}");
            return vsync_sec;
        }

        if let Some((width, height)) = self
            .surfaces
            .get_mut(&viewport_id)
            .and_then(|surface_state| surface_state.pending_resize.take())
        {
            self.resize_and_generate_depth_texture_view_and_msaa_view(viewport_id, width, height);
        }

        let Some(render_state) = self.render_state.as_mut() else {
            return vsync_sec;
        };

        let mut render_queue_guard = RendererQueueGuard {
            queue: &render_state.queue,
            commands_submitted: false,
        };

        let Some(surface_state) = self.surfaces.get_mut(&viewport_id) else {
            return vsync_sec;
        };

        #[cfg(target_os = "windows")]
        {
            let background_bits = clear_color.map(f32::to_bits);
            if surface_state.presented_background != Some(background_bits)
                && set_dx12_surface_background(&surface_state.surface, clear_color)
            {
                surface_state.presented_background = Some(background_bits);
            }
        }

        let mut encoder =
            render_state
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("encoder"),
                });

        // Upload all resources for the GPU.
        let screen_descriptor = renderer::ScreenDescriptor {
            size_in_pixels: [surface_state.width, surface_state.height],
            pixels_per_point,
        };

        let user_cmd_bufs = {
            let mut renderer = render_state.renderer.write();
            #[expect(clippy::iter_over_hash_type)] // Order doesn't matter here
            for (id, image_deltas) in textures_delta.set.drain() {
                for image_delta in image_deltas {
                    renderer.update_texture(
                        &render_state.device,
                        &render_state.queue,
                        id,
                        &image_delta,
                    );
                    if self.device_recovery.is_requested() {
                        return vsync_sec;
                    }
                }
            }

            renderer.update_buffers(
                &render_state.device,
                &render_state.queue,
                &mut encoder,
                clipped_primitives,
                &screen_descriptor,
            )
        };

        if surface_state.needs_reconfigure {
            Self::configure_surface(surface_state, render_state, &self.config.surface);
            surface_state.needs_reconfigure = false;
        }

        let output_frame = {
            profiling::scope!("get_current_texture");
            // This is what vsync-waiting happens on my Mac.
            let start = web_time::Instant::now();
            let output_frame = surface_state.surface.get_current_texture();
            vsync_sec += start.elapsed().as_secs_f32();
            output_frame
        };

        // `None` when there is no frame to present to. A capture is rendered to its own
        // texture and copied back to the cpu, so it is served even then — that is how a hidden
        // window, which the compositor gives no surface texture, is screenshotted at all.
        let output_frame = match output_frame {
            wgpu::CurrentSurfaceTexture::Success(frame) => Some(frame),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                surface_state.needs_reconfigure = true;
                Some(frame)
            }
            other => {
                match (*self.config.on_surface_status)(&other) {
                    SurfaceErrorAction::Reconfigure => {
                        Self::configure_surface(surface_state, render_state, &self.config.surface);
                        self.context.request_repaint_of(viewport_id);
                    }
                    SurfaceErrorAction::RecreateSurface => {
                        // Because of ownership, I could not find an easy way to do a full recovery here,
                        // as that would involve dropping the old surface and creating a new one.
                        // For now, we defer the recreation to the beginning of the next frame (which
                        // we ensure to arrive via `request_repaint_of`). A cleaner solution would be
                        // to untangle the ownership of `RenderState`.
                        surface_state.needs_recreate = true;
                        self.context.request_repaint_of(viewport_id);
                    }
                    SurfaceErrorAction::SkipFrame => {}
                }
                if !capture {
                    return vsync_sec;
                }
                None
            }
        };

        let mut capture_buffer = None;
        {
            let renderer = render_state.renderer.read();

            let target_texture = if capture {
                // The frame we would have presented decides the capture, when there is one.
                // Without it we have only the surface we configured, which is the same thing
                // as long as no resize is in flight.
                let (size, format) = match &output_frame {
                    Some(output_frame) => {
                        (output_frame.texture.size(), output_frame.texture.format())
                    }
                    None => (
                        wgpu::Extent3d {
                            width: surface_state.surface_width,
                            height: surface_state.surface_height,
                            depth_or_array_layers: 1,
                        },
                        render_state.target_format,
                    ),
                };
                if size.width == 0 || size.height == 0 {
                    log::warn!("Cannot capture a screenshot of a zero-sized surface");
                    return vsync_sec;
                }

                let capture_state = self
                    .screen_capture_state
                    .get_or_insert_with(|| CaptureState::new(&render_state.device, size, format));
                capture_state.update(&render_state.device, size);

                &capture_state.texture
            } else if let Some(output_frame) = &output_frame {
                &output_frame.texture
            } else {
                // Unreachable: without a frame to present to, and with nothing to capture,
                // we returned above.
                return vsync_sec;
            };
            let target_view = target_texture.create_view(&wgpu::TextureViewDescriptor::default());

            let (view, resolve_target) = (self.options.msaa_samples > 1)
                .then_some(self.msaa_texture_view.get(&viewport_id))
                .flatten()
                .map_or((&target_view, None), |texture_view| {
                    (texture_view, Some(&target_view))
                });

            let render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui_render"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear_color[0] as f64,
                            g: clear_color[1] as f64,
                            b: clear_color[2] as f64,
                            a: clear_color[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: self.depth_texture_view.get(&viewport_id).map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: self
                            .options
                            .depth_stencil_format
                            .is_some_and(|depth_stencil_format| {
                                depth_stencil_format.has_depth_aspect()
                            })
                            .then_some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                // It is very unlikely that the depth buffer is needed after egui finished rendering
                                // so no need to store it. (this can improve performance on tiling GPUs like mobile chips or Apple Silicon)
                                store: wgpu::StoreOp::Discard,
                            }),
                        stencil_ops: self
                            .options
                            .depth_stencil_format
                            .is_some_and(|depth_stencil_format| {
                                depth_stencil_format.has_stencil_aspect()
                            })
                            .then_some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(0),
                                store: wgpu::StoreOp::Discard,
                            }),
                    }
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // Forgetting the pass' lifetime means that we are no longer compile-time protected from
            // runtime errors caused by accessing the parent encoder before the render pass is dropped.
            // Since we don't pass it on to the renderer, we should be perfectly safe against this mistake here!
            renderer.render(
                &mut render_pass.forget_lifetime(),
                clipped_primitives,
                &screen_descriptor,
            );

            if capture && let Some(capture_state) = &mut self.screen_capture_state {
                capture_buffer = Some(capture_state.copy_textures(
                    &render_state.device,
                    output_frame.as_ref(),
                    &mut encoder,
                ));
            }
        }

        let encoded = {
            profiling::scope!("CommandEncoder::finish");
            encoder.finish()
        };

        // Submit the commands: both the main buffer and user-defined ones.
        let submission = {
            profiling::scope!("Queue::submit");
            // wgpu doesn't document where vsync can happen. Maybe here?
            let start = web_time::Instant::now();
            let submission = render_state
                .queue
                .submit(core::iter::chain(user_cmd_bufs, [encoded]));
            vsync_sec += start.elapsed().as_secs_f32();
            submission
        };

        // Ensure that the queue guard does not do unnecessary work when dropped
        render_queue_guard.commands_submitted = true;

        // Free textures marked for destruction **after** queue submit since they might still be used in the current frame.
        // Calling `wgpu::Texture::destroy` on a texture that is still in use would invalidate the command buffer(s) it is used in.
        // However, once we called `wgpu::Queue::submit`, it is up for wgpu to determine how long the underlying gpu resource has to live.
        {
            let mut renderer = render_state.renderer.write();
            #[expect(clippy::iter_over_hash_type)] // Order doesn't matter here
            for id in textures_delta.free.drain() {
                renderer.free_texture(&id);
            }
        }

        let reads_back_capture = if let Some(capture_buffer) = capture_buffer
            && let Some(screen_capture_state) = &mut self.screen_capture_state
        {
            screen_capture_state.read_screen_rgba(capture_buffer, capture_data);
            true
        } else {
            false
        };

        if let Some(output_frame) = output_frame {
            window.pre_present_notify();

            profiling::scope!("present");
            // wgpu doesn't document where vsync can happen. Maybe here?
            let start = web_time::Instant::now();
            render_state.queue.present(output_frame);
            vsync_sec += start.elapsed().as_secs_f32();
        }

        cfg_select! {
            not(target_arch = "wasm32") => {
                if reads_back_capture {
                    if self.readback_waiter.is_none() {
                        match ReadbackWaiter::new(render_state.device.clone()) {
                            Ok(waiter) => self.readback_waiter = Some(waiter),
                            Err(err) => log::warn!("Failed to start the screenshot readback thread: {err}"),
                        }
                    }
                    let sent = self
                        .readback_waiter
                        .as_ref()
                        .is_some_and(|waiter| waiter.submissions.send(submission.clone()).is_ok());
                    if !sent {
                        // Without the thread, wait here. That blocks painting, but the screenshot still arrives.
                        wait_for_readback(&render_state.device, submission);
                    }
                }
            }
            _ => {
                // The browser runs the readback callbacks by itself.
                _ = (reads_back_capture, submission);
            }
        }

        vsync_sec
    }

    pub fn gc_viewports(&mut self, active_viewports: &ViewportIdSet) {
        self.window_targets
            .retain(|id, _| active_viewports.contains(id));
        self.surfaces.retain(|id, _| active_viewports.contains(id));
        self.depth_texture_view
            .retain(|id, _| active_viewports.contains(id));
        self.msaa_texture_view
            .retain(|id, _| active_viewports.contains(id));
    }

    #[expect(clippy::needless_pass_by_ref_mut, clippy::unused_self)]
    pub fn destroy(&mut self) {
        // TODO(emilk): something here?
    }
}

/// The size a window's surface should have: the area egui lays out over.
///
/// That is [`winit::window::Window::inner_size`], except on iOS where it is
/// [`winit::window::Window::outer_size`]: there `inner_size` is only the safe area, while
/// `egui_winit::screen_size_in_pixels` lays egui out over the whole screen. A surface sized
/// to the safe area would be stretched over the screen by the OS.
pub fn surface_size(window: &winit::window::Window) -> winit::dpi::PhysicalSize<u32> {
    if cfg!(target_os = "ios") {
        window.outer_size()
    } else {
        window.inner_size()
    }
}

#[cfg(test)]
mod device_recovery_tests {
    use super::{ManagedTextureCache, Painter, is_device_loss_followup};
    use epaint::{
        Color32, ColorImage, ImageDelta, TextureId,
        textures::{TextureOptions, TexturesDelta},
    };

    #[test]
    fn managed_texture_cache_merges_partial_updates() {
        let id = TextureId::Managed(7);
        let base = ColorImage::filled([3, 2], Color32::BLACK);
        let patch = ColorImage::filled([2, 1], Color32::WHITE);
        let mut cache = ManagedTextureCache::default();

        let mut base_delta = TexturesDelta::default();
        base_delta.push(id, ImageDelta::full(base, TextureOptions::LINEAR));
        cache.apply(&base_delta);
        base_delta.clear();
        let mut patch_delta = TexturesDelta::default();
        patch_delta.push(
            id,
            ImageDelta::partial([1, 1], patch, TextureOptions::NEAREST),
        );
        cache.apply(&patch_delta);
        patch_delta.clear();

        let restored = cache.full_deltas();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].0, id);
        assert_eq!(restored[0].1.options, TextureOptions::NEAREST);
        let epaint::ImageData::Color(image) = &restored[0].1.image;
        assert_eq!(
            image.pixels,
            vec![
                Color32::BLACK,
                Color32::BLACK,
                Color32::BLACK,
                Color32::BLACK,
                Color32::WHITE,
                Color32::WHITE,
            ]
        );
    }

    #[test]
    fn managed_texture_cache_drops_freed_textures() {
        let id = TextureId::Managed(3);
        let mut cache = ManagedTextureCache::default();
        let mut create_delta = TexturesDelta::default();
        create_delta.push(
            id,
            ImageDelta::full(
                ColorImage::filled([1, 1], Color32::WHITE),
                TextureOptions::LINEAR,
            ),
        );
        cache.apply(&create_delta);
        create_delta.clear();
        let mut free_delta = TexturesDelta::default();
        free_delta.free(id);
        cache.apply(&free_delta);
        free_delta.clear();

        assert!(cache.full_deltas().is_empty());
    }

    #[test]
    fn recognizes_only_invalid_egui_resources_as_loss_followups() {
        assert!(is_device_loss_followup(
            "Texture with 'egui_texid_Managed(1)' label is invalid"
        ));
        assert!(is_device_loss_followup(
            "CommandEncoder with 'encoder' label is invalid"
        ));
        assert!(is_device_loss_followup(
            "Buffer with 'egui_uniform_buffer' label is invalid"
        ));
        assert!(is_device_loss_followup(
            "RenderPipeline with 'egui_pipeline' label is invalid"
        ));
        assert!(!is_device_loss_followup(
            "Texture with 'application_texture' label is invalid"
        ));
        assert!(!is_device_loss_followup(
            "RenderPipeline with 'application_pipeline' label is invalid"
        ));
    }

    #[test]
    fn composition_surface_capacity_covers_monitor_and_only_grows() {
        assert_eq!(
            super::reserved_surface_extent(0, 1_200, 2_560, 8_192),
            2_560
        );
        assert_eq!(
            super::reserved_surface_extent(2_560, 2_000, 2_560, 8_192),
            2_560
        );
        assert_eq!(
            super::reserved_surface_extent(2_560, 3_000, 2_560, 8_192),
            3_840
        );
        assert_eq!(
            super::reserved_surface_extent(7_000, 9_000, 2_560, 8_192),
            8_192
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires a native GPU and hidden window"]
    fn recreates_destroyed_device_and_reuploads_managed_textures() {
        use crate::{RendererOptions, WgpuConfiguration};
        use std::{sync::Arc, time::Duration};
        use winit::{
            application::ApplicationHandler,
            event::WindowEvent,
            event_loop::{ActiveEventLoop, EventLoop},
            platform::windows::EventLoopBuilderExtWindows,
            window::{Window, WindowId},
        };

        struct RecoverySmokeTest {
            passed: bool,
        }

        impl ApplicationHandler for RecoverySmokeTest {
            fn resumed(&mut self, event_loop: &ActiveEventLoop) {
                let window = Arc::new(
                    event_loop
                        .create_window(
                            Window::default_attributes()
                                .with_title("egui-wgpu device recovery smoke test")
                                .with_visible(false)
                                .with_inner_size(winit::dpi::PhysicalSize::new(64, 64)),
                        )
                        .expect("failed to create hidden recovery test window"),
                );
                let context = egui::Context::default();
                let mut painter = pollster::block_on(Painter::new(
                    context,
                    WgpuConfiguration::default(),
                    false,
                    RendererOptions::default(),
                ));
                pollster::block_on(
                    painter.set_window(egui::ViewportId::ROOT, Some(Arc::clone(&window))),
                )
                .expect("failed to initialize recovery test surface");

                let texture_id = TextureId::Managed(42);
                let mut initial_texture_delta = TexturesDelta::default();
                initial_texture_delta.push(
                    texture_id,
                    ImageDelta::full(
                        ColorImage::filled([1, 1], Color32::WHITE),
                        TextureOptions::LINEAR,
                    ),
                );
                painter.paint_and_update_textures(
                    egui::ViewportId::ROOT,
                    1.0,
                    [0.0; 4],
                    &[],
                    &mut initial_texture_delta,
                    vec![],
                    &window,
                );

                let old_render_state = painter
                    .render_state()
                    .expect("initial render state was not created");
                old_render_state.device.destroy();
                for _ in 0..20 {
                    let _ = old_render_state.device.poll(wgpu::PollType::Poll);
                    if painter.device_recovery.is_requested() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert!(
                    painter.device_recovery.is_requested(),
                    "destroying the device did not trigger its loss callback"
                );

                let mut empty_texture_delta = TexturesDelta::default();
                painter.paint_and_update_textures(
                    egui::ViewportId::ROOT,
                    1.0,
                    [0.0; 4],
                    &[],
                    &mut empty_texture_delta,
                    vec![],
                    &window,
                );

                let new_render_state = painter
                    .render_state()
                    .expect("replacement render state was not created");
                assert!(!painter.device_recovery.is_requested());
                assert!(
                    new_render_state
                        .renderer
                        .read()
                        .texture(&texture_id)
                        .is_some(),
                    "managed texture was not restored on the replacement device"
                );

                let texture = new_render_state
                    .device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("recovery_smoke_texture"),
                        size: wgpu::Extent3d {
                            width: 1,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    });
                let _view = texture.create_view(&wgpu::TextureViewDescriptor::default());

                self.passed = true;
                event_loop.exit();
            }

            fn window_event(
                &mut self,
                _event_loop: &ActiveEventLoop,
                _window_id: WindowId,
                _event: WindowEvent,
            ) {
            }
        }

        let mut builder = EventLoop::builder();
        builder.with_any_thread(true);
        let event_loop = builder.build().expect("failed to create test event loop");
        let mut test = RecoverySmokeTest { passed: false };
        event_loop
            .run_app(&mut test)
            .expect("recovery test event loop failed");
        assert!(test.passed);
    }
}
