//! WRY mini-app for turning raster images into editable SVG artwork.

mod assets;
mod input_policy;
mod ipc;
mod runtime;
mod window;

use std::sync::Once;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::component_registry::web_assets::WebAssetComponent;

pub(super) const WM_APP_SHOW: u32 = WM_USER + 471;
pub(super) const WM_APP_SYNC: u32 = WM_USER + 472;
pub(super) const WM_APP_PREVIEW_REPLY: u32 = WM_USER + 473;
pub(super) const WM_APP_IPC_REPLY: u32 = WM_USER + 474;
pub(super) const WM_APP_REMOVE: u32 = WM_USER + 475;
pub(super) const WINDOW_SIZE_FILE: &str = "image-to-svg-window.json";

pub(super) static REGISTER_CLASS: Once = Once::new();
pub(super) static WINDOW: crate::overlay::window_slot::WindowSlot =
    crate::overlay::window_slot::WindowSlot::new();

thread_local! {
    pub(super) static WEBVIEW: std::cell::RefCell<Option<wry::WebView>> =
        const { std::cell::RefCell::new(None) };
    pub(super) static WEB_CONTEXT: std::cell::RefCell<Option<crate::overlay::webview_runtime::ManagedContext>> =
        const { std::cell::RefCell::new(None) };
    pub(super) static ASSET_PACK: std::cell::RefCell<Option<crate::component_registry::web_assets::WebAssetPack>> =
        const { std::cell::RefCell::new(None) };
}

fn admit_dropped_images(paths: Vec<std::path::PathBuf>) -> Result<Vec<std::path::PathBuf>, String> {
    crate::overlay::creation_file_dialogs::admit_image_paths(
        paths,
        crate::overlay::creation_file_dialogs::MAX_BATCH_IMAGES,
        crate::overlay::creation_file_dialogs::MAX_BATCH_BYTES,
    )
}

pub fn show_image_to_svg() {
    if crate::overlay::three_d_generator::is_removal_requested() {
        return;
    }
    if !crate::creation_feature_availability::request_image_to_svg_entry() {
        return;
    }
    let capability = crate::runtime_support::require_webview2(
        crate::runtime_support::WebViewFeature::ImageToSvg,
    );
    if !capability.is_supported() {
        crate::runtime_support::notify_capability_issue(&capability);
        return;
    }
    crate::component_registry::web_assets::launch_when_ready(
        WebAssetComponent::ImageToSvg,
        window::show,
    );
}

pub(crate) fn are_web_assets_installed() -> bool {
    crate::component_registry::web_assets::is_installed_for_display(WebAssetComponent::ImageToSvg)
}

pub(crate) fn web_assets_dir() -> std::path::PathBuf {
    crate::component_registry::web_assets::component_dir(WebAssetComponent::ImageToSvg)
}

pub(crate) fn download_web_assets(
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    use_badge: bool,
) -> anyhow::Result<()> {
    crate::component_registry::web_assets::download_from_manager(
        WebAssetComponent::ImageToSvg,
        stop,
        use_badge,
    )
}

pub(crate) fn remove_web_assets() -> anyhow::Result<()> {
    stop_for_component_removal(Instant::now() + Duration::from_secs(5))?;
    crate::component_registry::web_assets::remove(WebAssetComponent::ImageToSvg)
}

pub(super) fn window_class_name() -> PCWSTR {
    w!("ImageToSvgWindowClass")
}

pub(super) fn window_title() -> String {
    crate::gui::locale::LocaleText::get(&current_ui_language())
        .shell
        .image_to_svg_title
        .to_string()
}

pub(super) fn current_ui_language() -> String {
    crate::APP
        .lock()
        .map(|app| app.config.ui_language.clone())
        .unwrap_or_else(|_| "en".to_string())
}

pub(super) fn product_key() -> &'static str {
    "svg"
}

pub fn update_settings() {
    if let Some(hwnd) = WINDOW.ready_hwnd() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_SYNC, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn shutdown() -> bool {
    crate::overlay::creation_close::begin_product(product_key());
    crate::overlay::creation_runtime::cancel_readiness("svg");
    runtime::cancel_for_shutdown()
        && crate::overlay::creation_delivery::cancel_product_intents(product_key())
}

pub(crate) fn stop_for_component_removal(deadline: Instant) -> anyhow::Result<()> {
    let mut cancelled = shutdown();
    loop {
        if let Some(hwnd) = WINDOW.hwnd() {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_REMOVE, WPARAM(0), LPARAM(0));
            }
        } else if !WINDOW.is_initializing() {
            if !cancelled {
                cancelled = shutdown();
            }
            if cancelled {
                return Ok(());
            }
        }
        if Instant::now() >= deadline {
            anyhow::bail!("Image to SVG did not stop before component removal timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
