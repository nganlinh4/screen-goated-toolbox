use std::sync::LazyLock;

#[path = "../../../../src/overlay/auto_copy_badge/mod.rs"]
pub mod auto_copy_badge;
#[path = "../../../../src/overlay/creation_file_identity.rs"]
mod creation_file_identity;
#[path = "../../../../src/overlay/display_placement.rs"]
pub(crate) mod display_placement;
pub mod html_components;
pub mod realtime_webview;
#[path = "../../../../src/overlay/screen_record/mod.rs"]
pub mod screen_record;
#[path = "../../../../src/overlay/shell_policy.rs"]
pub mod shell_policy;
#[path = "../../../../src/overlay/storage_files.rs"]
pub(crate) mod storage_files;
pub mod utils;
#[path = "../../../../src/overlay/webview_cache.rs"]
pub(crate) mod webview_cache;
#[path = "../../../../src/overlay/webview_diagnostics.rs"]
pub mod webview_diagnostics;
#[path = "../../../../src/overlay/webview_init.rs"]
pub mod webview_init;
#[path = "../../../../src/overlay/webview_runtime.rs"]
pub mod webview_runtime;
#[path = "../../../../src/overlay/window_selector/mod.rs"]
pub mod window_selector;

pub static GLOBAL_WEBVIEW_MUTEX: LazyLock<std::sync::Mutex<()>> =
    LazyLock::new(|| std::sync::Mutex::new(()));

// The standalone worker has no packed template runtime.
pub(crate) use std::format as format_page;
