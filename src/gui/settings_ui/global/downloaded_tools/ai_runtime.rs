use crate::component_registry::local_asr::{ComponentStatus, Runtime};
use crate::gui::locale::LocaleText;
use crate::gui::theme::AppTheme;
use eframe::egui;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use super::component_row::{ComponentState, RowAction, RowOperations, render_component_row};
use super::status_cache::StatusCache;
use super::utils::{format_size, start_install, start_removal, tool_card};

static ONNX_STATUS: LazyLock<Arc<StatusCache<ComponentStatus>>> = LazyLock::new(StatusCache::new);
static OPENVINO_STATUS: LazyLock<Arc<StatusCache<ComponentStatus>>> =
    LazyLock::new(StatusCache::new);
static VC_STATUS: LazyLock<
    Arc<StatusCache<crate::component_registry::vc_runtime::VcRuntimeStatus>>,
> = LazyLock::new(StatusCache::new);
const STATUS_TTL: Duration = Duration::from_millis(500);
const INSTALL_VC: &str = "downloaded-tools:install-vc-runtime";

pub(super) fn invalidate_statuses() {
    ONNX_STATUS.invalidate();
    OPENVINO_STATUS.invalidate();
    VC_STATUS.invalidate();
}

/// What the settings row of one AI runtime works with.
struct RuntimeRow {
    status: &'static LazyLock<Arc<StatusCache<ComponentStatus>>>,
    operations: RowOperations,
}

fn runtime_row(runtime: Runtime) -> RuntimeRow {
    match runtime {
        Runtime::Graphics => RuntimeRow {
            status: &ONNX_STATUS,
            operations: RowOperations {
                install: Some("downloaded-tools:install-onnx-runtime"),
                removal: "remove:onnx-directml-runtime",
            },
        },
        Runtime::Processor => RuntimeRow {
            status: &OPENVINO_STATUS,
            operations: RowOperations {
                install: Some("downloaded-tools:install-openvino-runtime"),
                removal: "remove:openvino-runtime",
            },
        },
    }
}

fn start_vc_install() {
    VC_STATUS.invalidate();
    start_install(INSTALL_VC, || {
        let _ = crate::component_registry::vc_runtime::start_install();
        VC_STATUS.invalidate();
    });
}

const REMOVE_VC_RUNTIME: &str = "remove:vc14-x64-runtime";

/// Native runtimes that downloadable engines share: the AI runtime this PC reads with
/// and the VC++ redistributable.
pub(super) fn render_shared_runtimes_card(ui: &mut egui::Ui, text: &LocaleText) {
    tool_card(ui, |ui| {
        ui.heading(text.auxiliary.managed_tools.tool_shared_runtimes_card);
        ui.add_space(4.0);
        let needed = Runtime::for_this_pc();
        for runtime in Runtime::ALL {
            render_ai_runtime_content(ui, text, runtime, runtime == needed);
        }
        render_vc_runtime_content(ui, text);
    });
}

/// A runtime this PC does not need only shows up while it takes up space.
fn render_ai_runtime_content(ui: &mut egui::Ui, text: &LocaleText, runtime: Runtime, needed: bool) {
    let RuntimeRow {
        status: cache,
        operations,
    } = runtime_row(runtime);
    let status = cache.watch(ui.ctx(), STATUS_TTL, move || runtime.status());
    let absent = matches!(
        status,
        None | Some(ComponentStatus::Missing | ComponentStatus::Unavailable)
    );
    if absent && !needed {
        return;
    }
    let state = match &status {
        None => ComponentState::Checking,
        Some(ComponentStatus::Installed { bytes, .. }) => ComponentState::Installed {
            summary: installed_summary(text, *bytes),
        },
        Some(ComponentStatus::Installing { progress }) => {
            ComponentState::Installing { percent: *progress }
        }
        Some(ComponentStatus::Error(message)) => ComponentState::Failed { message },
        Some(ComponentStatus::Missing) => ComponentState::Missing,
        Some(ComponentStatus::Unavailable) => ComponentState::Unavailable,
    };
    let labels = &text.auxiliary.managed_tools;
    let (label, description) = match runtime {
        Runtime::Graphics => (labels.tool_onnx_runtime, labels.tool_desc_onnx_runtime),
        Runtime::Processor => (
            labels.tool_openvino_runtime,
            labels.tool_desc_openvino_runtime,
        ),
    };
    let RowOperations { install, removal } = operations;
    match render_component_row(ui, text, label, operations, state) {
        Some(RowAction::Install) => {
            cache.invalidate();
            start_install(install.unwrap_or(removal), move || {
                runtime.start_install();
                cache.invalidate();
            });
        }
        Some(RowAction::Remove) => start_removal(
            removal,
            label.to_string(),
            move || runtime.remove(),
            || cache.invalidate(),
        ),
        None => {}
    }
    super::utils::tool_description(ui, labels, description, || match &status {
        Some(ComponentStatus::Installed { version, .. }) => Some(version.to_string()),
        _ => runtime.version_label(),
    });
    if let Some(message) = runtime.notice() {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(message).color(AppTheme::from_ui(ui).danger_text()));
    }
    ui.add_space(4.0);
}

fn render_vc_runtime_content(ui: &mut egui::Ui, text: &LocaleText) {
    use crate::component_registry::vc_runtime::{self, VcRuntimeStatus};

    let theme = AppTheme::from_ui(ui);
    let status = VC_STATUS.watch(ui.ctx(), STATUS_TTL, vc_runtime::current_status);
    let state = match &status {
        None => ComponentState::Checking,
        Some(VcRuntimeStatus::Installed { bytes, .. }) => ComponentState::Installed {
            summary: installed_summary(text, *bytes),
        },
        Some(VcRuntimeStatus::Installing { progress }) => {
            ComponentState::Installing { percent: *progress }
        }
        Some(VcRuntimeStatus::Error(message)) => ComponentState::Failed { message },
        Some(VcRuntimeStatus::Missing) => ComponentState::Missing,
        Some(VcRuntimeStatus::Unavailable) => ComponentState::Unavailable,
    };
    let title = text.auxiliary.managed_tools.tool_vc_runtime;
    let operations = RowOperations {
        install: Some(INSTALL_VC),
        removal: REMOVE_VC_RUNTIME,
    };
    match render_component_row(ui, text, title, operations, state) {
        Some(RowAction::Install) => start_vc_install(),
        Some(RowAction::Remove) => start_removal(
            REMOVE_VC_RUNTIME,
            title.to_string(),
            vc_runtime::remove,
            || VC_STATUS.invalidate(),
        ),
        None => {}
    }
    let labels = &text.auxiliary.managed_tools;
    super::utils::tool_description(ui, labels, labels.tool_desc_vc_runtime, || match &status {
        Some(VcRuntimeStatus::Installed { version, .. }) => Some(version.to_string()),
        _ => vc_runtime::version_label(),
    });
    if let Some(message) = vc_runtime::current_notice() {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(message).color(theme.danger_text()));
    }
}

fn installed_summary(text: &LocaleText, bytes: u64) -> String {
    text.auxiliary
        .managed_tools
        .tool_status_installed
        .replace("{}", &format_size(bytes))
}
