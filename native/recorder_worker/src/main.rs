#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "512"]

mod api;
#[path = "../../../src/assets.rs"]
mod assets;
#[path = "../../../src/atomic_json.rs"]
mod atomic_json;
#[path = "../../../src/audio_input.rs"]
mod audio_input;
#[path = "../../../src/bg_thread.rs"]
mod bg_thread;
#[path = "../../../src/com_scope.rs"]
mod com_scope;
mod config;
// The worker shows no credential badges; the shared parity test still runs here.
#[cfg(test)]
#[path = "../../../src/credential_error.rs"]
mod credential_error;
#[path = "../../../src/crypto.rs"]
mod crypto;
#[path = "../../../src/debug_log.rs"]
mod debug_log;
mod gui;
#[path = "../../../src/image_decode.rs"]
mod image_decode;
mod initialization;
#[path = "../../../src/install_activity.rs"]
mod install_activity;
#[path = "../../../src/lang_detect.rs"]
mod lang_detect;
#[path = "../../../src/loopback_resource.rs"]
mod loopback_resource;
#[path = "../../../src/model_config.rs"]
mod model_config;
#[path = "../../../src/model_feed.rs"]
mod model_feed;
#[path = "../../../src/mp3_decode.rs"]
mod mp3_decode;
#[cfg(windows)]
#[path = "../../../src/native_file_dialog.rs"]
mod native_file_dialog;
mod overlay;
#[path = "../../../src/paths.rs"]
mod paths;
#[path = "../../../src/process_job.rs"]
mod process_job;
#[path = "../../../src/process_output.rs"]
mod process_output;
#[path = "../../../src/retry_model_chain.rs"]
mod retry_model_chain;
#[path = "../../../src/runtime_support/webview_capability.rs"]
mod runtime_support;
#[path = "../../../src/system_command.rs"]
mod system_command;
mod task_runtime;
mod usage_stats;
#[path = "../../../src/user_failure/report.rs"]
mod user_failure;
#[path = "../../../src/verified_scratch.rs"]
mod verified_scratch;
#[path = "../../../src/webview_bridge.rs"]
mod webview_bridge;
#[path = "../../../src/win_gdi.rs"]
mod win_gdi;
#[path = "../../../src/win_raii.rs"]
mod win_raii;
mod win_types;

mod hotkey;

pub struct AppState {
    pub config: config::Config,
    pub model_usage_stats: usage_stats::UsageStore,
}

pub static APP: std::sync::LazyLock<std::sync::Arc<std::sync::Mutex<AppState>>> =
    std::sync::LazyLock::new(|| {
        std::sync::Arc::new(std::sync::Mutex::new(AppState {
            config: config::load_config(),
            model_usage_stats: usage_stats::UsageStore::new(),
        }))
    });

pub(crate) use config::load_config;

pub const WINDOW_WIDTH: f32 = 1250.0;
pub const WINDOW_HEIGHT: f32 = 650.0;
pub const MIN_WINDOW_WIDTH: f32 = 1245.0;
pub const MIN_WINDOW_HEIGHT: f32 = 660.0;

fn main() {
    paths::isolate_inherited_credentials(&["SGT_RECORDER_LAUNCH_TOKEN"]);
    if let Err(error) = overlay::screen_record::run_worker() {
        eprintln!("Screen Recorder worker failed: {error:#}");
        std::process::exit(1);
    }
}
