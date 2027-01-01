mod arguments;
mod elevated_environment;
mod gpu_preload;
mod headless;
mod replay;
mod reset_webview;
mod settings_window;
mod single_instance;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use settings_window::native_options_for_wgpu;

use arguments::StartupArgs;
use single_instance::InstanceOutcome;
use std::process::ExitCode;

// Native geometry probes relaunch the same isolated app many times. Background
// updates would change the fixture and issue remote checks on every sample.
pub(crate) fn automatic_refresh_enabled() -> bool {
    #[cfg(debug_assertions)]
    let probing = crate::gui::window_state::acceptance::enabled();
    #[cfg(not(debug_assertions))]
    let probing = false;
    !probing
}

pub(crate) fn run() -> eframe::Result<ExitCode> {
    let successor_reservation = crate::runtime_support::has_restart_parent_marker()
        .then(single_instance::reserve_successor_handoff)
        .flatten();
    if let Err(error) = crate::runtime_support::await_previous_process() {
        eprintln!("Could not wait for the previous application instance: {error:#}");
        return Ok(ExitCode::FAILURE);
    }
    crate::paths::migrate_legacy_storage_roots();
    if let Some(code) = crate::crash_report::run_monitor_if_requested() {
        return Ok(if code == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    let startup_args = StartupArgs::collect();
    crate::initialization::setup_crash_handler();
    // Before any window, so every one of this process's windows is DPI-aware.
    crate::initialization::set_process_dpi_awareness();

    if crate::overlay::realtime_webview::is_child_process() {
        crate::initialization::init_com_and_dpi();
        if let Err(error) = crate::overlay::realtime_webview::run_child() {
            eprintln!("realtime compositor failed: {error:#}");
            crate::crash_report::exit(1, &format!("realtime-compositor-error: {error:#}"));
        }
        return Ok(ExitCode::SUCCESS);
    }
    if crate::overlay::status_compositor::is_child_process() {
        crate::initialization::init_com_and_dpi();
        if let Err(error) = crate::overlay::status_compositor::run_child() {
            eprintln!("status compositor failed: {error:#}");
            crate::crash_report::exit(1, &format!("status-compositor-error: {error:#}"));
        }
        return Ok(ExitCode::SUCCESS);
    }
    if crate::overlay::result::scene_compositor::is_child_process() {
        crate::initialization::init_com_and_dpi();
        if let Err(error) = crate::overlay::result::scene_compositor::run_child() {
            eprintln!("result compositor failed: {error:#}");
            crate::crash_report::exit(1, &format!("result-compositor-error: {error:#}"));
        }
        return Ok(ExitCode::SUCCESS);
    }
    elevated_environment::remove_untrusted_browser_overrides();
    crate::component_registry::embedded_catalog();

    if crate::initialization::setup_console_utf8() {
        println!("[Console] UTF-8 input/output enabled");
    } else {
        eprintln!("[Console] WARNING: failed to enable UTF-8 input/output");
    }

    crate::log_info!("========================================");
    crate::log_info!(
        "Screen Goated Toolbox v{} STARTUP",
        env!("CARGO_PKG_VERSION")
    );
    crate::log_info!("========================================");

    if let Some(exit_code) = headless::run_after_bootstrap(&startup_args) {
        crate::crash_report::exit(exit_code, "headless-complete");
    }

    let screen_record_wry_smoke = startup_args.configure_screen_record_wry_smoke();
    let creation_ui_test = startup_args.configure_creation_ui_test();
    let screen_translate_ui_test = startup_args.screen_translate_ui_test();
    let screen_translate_ui_test_image = startup_args.screen_translate_ui_test_image();
    let screen_translate_lab_queue = startup_args.screen_translate_lab_queue();
    let result_compositor_smoke = startup_args.result_compositor_smoke();
    let status_compositor_smoke = startup_args.status_compositor_smoke();
    let realtime_compositor_smoke = startup_args.realtime_compositor_smoke();
    let compositor_smoke =
        result_compositor_smoke || status_compositor_smoke || realtime_compositor_smoke;
    let isolated_ui_test = screen_record_wry_smoke
        || creation_ui_test.is_some()
        || screen_translate_ui_test
        || screen_translate_lab_queue.is_some()
        || compositor_smoke;

    let _ = crate::RESTORE_EVENT.as_ref();
    // Establish process ownership before cleanup, installation, registry edits,
    // or update application. Component operations also hold their own named
    // mutation mutex for headless/test processes that intentionally bypass the
    // desktop singleton.
    let primary_instance = match single_instance::acquire(&startup_args, isolated_ui_test) {
        InstanceOutcome::Primary(instance) => instance,
        InstanceOutcome::SecondaryNotified => return Ok(ExitCode::SUCCESS),
        InstanceOutcome::SecondaryFailed => return Ok(ExitCode::FAILURE),
    };
    drop(successor_reservation);
    let _single_instance_mutex = primary_instance.guard;
    if let Err(error) = reset_webview::clear_pending_webview(primary_instance.owns_activation) {
        crate::log_info!("[WebViewReset] reset remains pending: {error}");
        reset_webview::report_failure();
        return Ok(ExitCode::FAILURE);
    }
    if primary_instance.owns_activation {
        crate::crash_report::cleanup_legacy_dumps_for_primary();
        crate::runtime_scratch::schedule_cleanup();
        crate::storage_usage::schedule_browser_cleanup();
        crate::app_activation::start_listener();
    }

    crate::startup_launch::maybe_delay_for_windows_autostart(startup_args.raw());
    // The compositor checks never open the settings window.
    let gpu = (!compositor_smoke).then(gpu_preload::begin);

    if let Err(error) = crate::component_registry::resume_pending_removals() {
        crate::log_info!("[Components] Pending removal maintenance failed: {error}");
    }
    if let Err(error) = crate::component_registry::external_tools::reconcile_interrupted_installs()
    {
        crate::log_info!("[Components] External-tool staging maintenance failed: {error}");
    }
    crate::component_registry::reconcile_interrupted_installs_in_background();
    crate::ui_assets::warm_in_background();
    crate::overlay::computer_control::clear_retained_history();
    let refresh = automatic_refresh_enabled();
    crate::component_registry::update_catalog::activate_at_startup(refresh);
    if refresh {
        crate::model_feed::store::refresh_in_background();
    }

    let isolated_root = crate::paths::runtime_state_root().is_some();
    let enable_isolated_hotkeys = std::env::var_os("SGT_ENABLE_ISOLATED_HOTKEYS").as_deref()
        == Some(std::ffi::OsStr::new("1"));
    let hotkeys_enabled = !isolated_ui_test && (!isolated_root || enable_isolated_hotkeys);
    let webview2_ready = crate::runtime_support::webview2_runtime_installed();
    if !webview2_ready {
        crate::log_info!("[WebView2] Runtime not detected — starting auto-install in background.");
        crate::runtime_support::start_webview2_runtime_install();
    } else if hotkeys_enabled {
        // Prepare both overlay browsers for the first desktop hotkey.
        // Hosts without a listener start only the renderers they actually use.
        crate::overlay::warm_start::request();
    }

    if !isolated_ui_test && !isolated_root {
        crate::log_info!("Ensuring context menu entry...");
        crate::registry_integration::ensure_context_menu_entry();
        crate::log_info!("Context menu entry ensured.");
    }

    crate::initialization::init_com_and_dpi();
    crate::initialization::enable_dark_mode_for_app();

    if hotkeys_enabled {
        std::thread::spawn(crate::hotkey::run_hotkey_listener);
    }

    crate::api::tts::init_tts();
    crate::api::gemini_live::init_gemini_live();
    crate::app_activation::mark_app_ready();

    let pending_file_path = match startup_args.validated_process_with_sgt_file() {
        Ok(path) => path,
        Err(error) => {
            crate::log_info!("[Activation] Could not open requested file: {error}");
            single_instance::report_activation_failure();
            None
        }
    };

    if startup_args.has("--restarted") {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(2500));
            let badge = crate::overlay::auto_copy_badge::locale_text();
            crate::overlay::auto_copy_badge::show_update_notification(
                badge.app_restarted_after_recovery,
            );
        });
    }

    if let Some(path) = &pending_file_path {
        crate::log_info!(
            "Check arguments: Found Process with SGT file path: {:?}",
            path
        );
    } else if startup_args.has(arguments::PROCESS_WITH_SGT_FLAG) {
        crate::log_info!("Check arguments: Process with SGT flag present but no valid file path");
    }

    crate::model_config::trigger_ollama_model_scan();

    if result_compositor_smoke {
        let exit = smoke_exit_code(crate::overlay::result::smoke::run());
        shutdown_compositors();
        return Ok(exit);
    }
    if status_compositor_smoke {
        let exit = smoke_exit_code(crate::overlay::status_compositor::smoke::run());
        shutdown_compositors();
        return Ok(exit);
    }
    if realtime_compositor_smoke {
        let exit = smoke_exit_code(crate::overlay::realtime_webview::smoke::run());
        shutdown_compositors();
        return Ok(exit);
    }

    let result = settings_window::run(
        screen_record_wry_smoke,
        creation_ui_test,
        screen_translate_ui_test,
        screen_translate_ui_test_image,
        screen_translate_lab_queue,
        pending_file_path,
        gpu,
    );
    shutdown_compositors();
    result?;
    Ok(ExitCode::SUCCESS)
}

fn shutdown_compositors() {
    crate::overlay::result::scene_compositor::shutdown_for_exit();
    crate::overlay::status_compositor::shutdown_for_exit();
    crate::overlay::realtime_webview::shutdown_for_exit();
}

fn smoke_exit_code(code: i32) -> ExitCode {
    if code == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
