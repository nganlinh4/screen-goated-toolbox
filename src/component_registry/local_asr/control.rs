//! Settings-side status, background install and removal of the local AI runtimes.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Result;

use super::validation::validate_delivery_status;
use super::{ARCHITECTURE, Runtime, ensure_runtime, optional_delivery, version_root};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ComponentStatus {
    Installed { bytes: u64, version: String },
    Installing { progress: f32 },
    Missing,
    Unavailable,
    Error(String),
}

/// What the settings show of one runtime's install.
struct Install {
    running: AtomicBool,
    progress: AtomicU32,
    notice: Mutex<Option<String>>,
}

impl Install {
    const fn new() -> Self {
        Self {
            running: AtomicBool::new(false),
            progress: AtomicU32::new(0),
            notice: Mutex::new(None),
        }
    }

    fn notice(&self) -> MutexGuard<'_, Option<String>> {
        self.notice
            .lock()
            .unwrap_or_else(|value| value.into_inner())
    }

    fn store_progress(&self, done: u64, total: u64) {
        let basis_points = done
            .saturating_mul(10_000)
            .checked_div(total.max(1))
            .unwrap_or(0);
        self.progress
            .store(basis_points.min(10_000) as u32, Ordering::Relaxed);
    }
}

static GRAPHICS: Install = Install::new();
static PROCESSOR: Install = Install::new();

impl Runtime {
    fn install(self) -> &'static Install {
        match self {
            Self::Graphics => &GRAPHICS,
            Self::Processor => &PROCESSOR,
        }
    }

    pub(super) fn is_installing(self) -> bool {
        self.install().running.load(Ordering::Acquire)
    }

    pub(crate) fn status(self) -> ComponentStatus {
        if self.is_installing() {
            return ComponentStatus::Installing {
                progress: self.install().progress.load(Ordering::Relaxed) as f32 / 100.0,
            };
        }
        let Some(delivery) = optional_delivery(self) else {
            return ComponentStatus::Unavailable;
        };
        match validate_delivery_status(delivery) {
            Ok(()) => ComponentStatus::Installed {
                bytes: delivery.unpacked_size_bytes,
                version: delivery.version.to_string(),
            },
            Err(error)
                if version_root(delivery.id, delivery.version).is_ok_and(|root| root.exists()) =>
            {
                ComponentStatus::Error(error.to_string())
            }
            Err(_) => ComponentStatus::Missing,
        }
    }

    pub(crate) fn notice(self) -> Option<String> {
        self.install().notice().clone()
    }

    pub(crate) fn version_label(self) -> Option<String> {
        optional_delivery(self).map(|delivery| format!("{} ({ARCHITECTURE})", delivery.version))
    }

    pub(crate) fn start_install(self) -> bool {
        let install = self.install();
        let ready = matches!(
            self.status(),
            ComponentStatus::Installed { .. } | ComponentStatus::Installing { .. }
        );
        if ready
            || install
                .running
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return false;
        }
        *install.notice() = None;
        let cancelled = Arc::new(AtomicBool::new(false));
        let Ok(activity) = crate::install_activity::register(cancelled.clone()) else {
            install.running.store(false, Ordering::Release);
            return false;
        };
        crate::bg_thread::spawn(move || {
            let _activity = activity;
            let name = self.localized_name();
            let badge = crate::overlay::auto_copy_badge::DownloadProgressBadge::new(name);
            let result = ensure_runtime(self, &cancelled, |done, total| {
                install.store_progress(done, total);
                badge.report(done, total);
            });
            if let Err(error) = result
                && !cancelled.load(Ordering::Acquire)
            {
                let line = super::super::install_notice::install_failure_line(
                    &error,
                    &crate::user_failure::ui_language(),
                );
                *install.notice() = Some(line);
                super::super::install_notice::notify_install_failed(name, &error, &cancelled);
            }
            install.progress.store(0, Ordering::Relaxed);
            install.running.store(false, Ordering::Release);
        });
        true
    }

    pub(crate) fn remove(self) -> Result<()> {
        let _owners = crate::overlay::component_removal::stop_audio_owners()?;
        super::super::request_remove_and_wait(self.id())?.into_result(self.id())?;
        *self.install().notice() = None;
        Ok(())
    }

    /// The runtime's name in the language of the interface.
    pub(crate) fn localized_name(self) -> &'static str {
        let language = crate::APP
            .lock()
            .map(|app| app.config.ui_language.clone())
            .unwrap_or_else(|_| "en".to_string());
        let names = crate::gui::locale::LocaleText::get(&language)
            .auxiliary
            .managed_tools;
        match self {
            Self::Graphics => names.tool_onnx_runtime,
            Self::Processor => names.tool_openvino_runtime,
        }
    }
}
