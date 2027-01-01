//! Gets a worker and the two runtimes it needs, and starts it.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};

use super::{AiWorker, WorkerUse};
use crate::component_registry::local_asr::{self, ComponentStatus, Runtime, RuntimeUse};
use crate::component_registry::vc_runtime::{self, VcRuntimeUse};
use crate::component_registry::{canonical_regular_dir, canonical_regular_file, worker_workspace};
use crate::overlay::auto_copy_badge::DownloadProgressBadge;
use crate::process_job::{HelperCommand, OwnedProcess};

/// Everything a worker runs from, held for as long as it runs.
pub(crate) struct Launch {
    id: &'static str,
    worker: WorkerUse,
    runtime: Runtime,
    runtime_files: RuntimeUse,
    vc: VcRuntimeUse,
}

/// How the one who waits hears about downloads.
pub(crate) struct Waiting<'a, C> {
    /// The name of the worker in the user's language.
    pub name: &'static str,
    /// Turns the name of a part that could not be installed into context of the error.
    pub failed: fn(&'static str) -> C,
    /// Hears how much of the worker itself has arrived.
    pub progress: &'a dyn Fn(u64, u64),
}

impl Launch {
    /// Installs what is missing. Each part shows a badge only while it really downloads.
    pub(crate) fn ensure<C>(
        worker: &'static AiWorker,
        runtime: Runtime,
        cancelled: &Arc<AtomicBool>,
        waiting: &Waiting<'_, C>,
    ) -> Result<Self>
    where
        C: std::fmt::Display + Send + Sync + 'static,
    {
        let started = std::time::Instant::now();
        let vc_name = vc_runtime_name();
        let badge = DownloadProgressBadge::new(vc_name);
        let vc = vc_runtime::ensure_component_with_cancel(cancelled, |done, total| {
            badge.report(done, total);
        })
        .with_context(|| (waiting.failed)(vc_name))?;
        badge.finish();
        let (runtime, runtime_files) = ensure_runtime(runtime, cancelled, waiting.failed)?;
        let badge = DownloadProgressBadge::new(waiting.name);
        let files = worker
            .ensure(cancelled, |done, total| {
                badge.report(done, total);
                (waiting.progress)(done, total);
            })
            .with_context(|| (waiting.failed)(waiting.name))?;
        badge.finish();
        if cancelled.load(Ordering::Acquire) {
            bail!("preparing {} was cancelled", worker.id);
        }
        crate::log_info!(
            "[Components] {} ready with {} after {:.0} ms",
            worker.id,
            runtime.id(),
            started.elapsed().as_secs_f64() * 1000.0
        );
        Ok(Self {
            id: worker.id,
            worker: files,
            runtime,
            runtime_files,
            vc,
        })
    }

    pub(crate) fn runtime(&self) -> Runtime {
        self.runtime
    }

    pub(crate) fn runtime_dir(&self) -> &Path {
        self.runtime_files.bin_dir()
    }

    pub(crate) fn model_dir(&self) -> &Path {
        self.worker.model_dir()
    }

    pub(crate) fn version(&self) -> &str {
        self.worker.version()
    }

    /// Starts the worker suspended, with pipes on all its ends.
    pub(crate) fn spawn<A: AsRef<OsStr>>(
        self: &Arc<Self>,
        arguments: impl IntoIterator<Item = A>,
        cancelled: &AtomicBool,
    ) -> Result<OwnedProcess> {
        let executable = canonical_regular_file(self.worker.executable(), "AI worker")?;
        let runtime = canonical_regular_dir(self.runtime_dir(), "AI runtime")?;
        let vc = canonical_regular_dir(self.vc.bin_dir(), "VC runtime")?;
        let system_root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| anyhow!("SystemRoot is unavailable"))?;
        let system32 = canonical_regular_dir(&system_root.join("System32"), "Windows System32")?;
        let path = search_path(&runtime, &vc, &system32)?;
        let temp = crate::paths::child_process_temp_dir()?;

        let mut command = HelperCommand::new(&executable);
        for argument in arguments {
            command.arg(argument);
        }
        command
            .current_dir(worker_workspace(self.id)?)
            .env_clear()
            .env("SystemRoot", &system_root)
            .env("WINDIR", &system_root)
            .env("PATH", path)
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .pipe_stdin();
        if cancelled.load(Ordering::Acquire) {
            bail!("starting {} was cancelled", self.id);
        }
        OwnedProcess::spawn_helper(&command, Arc::clone(self))
            .with_context(|| format!("start AI worker '{}'", executable.display()))
    }
}

/// Installs a worker ahead of its first use and tells the user if that fails.
pub(crate) fn install(
    worker: &'static AiWorker,
    name: &'static str,
    stop: &Arc<AtomicBool>,
) -> Result<()> {
    let _activity = crate::install_activity::register(Arc::clone(stop))?;
    let waiting = Waiting {
        name,
        failed: |part| format!("{part} install failed"),
        progress: &|_, _| {},
    };
    Launch::ensure(worker, Runtime::for_this_pc(), stop, &waiting)
        .map(drop)
        .inspect_err(|error| {
            crate::component_registry::install_notice::notify_install_failed(name, error, stop);
        })
}

fn vc_runtime_name() -> &'static str {
    crate::gui::locale::LocaleText::get(&crate::user_failure::ui_language())
        .auxiliary
        .managed_tools
        .tool_vc_runtime
}

/// The wanted runtime. If it cannot be downloaded now, the other one still works, only
/// slower, when it is already here.
fn ensure_runtime<C>(
    wanted: Runtime,
    cancelled: &Arc<AtomicBool>,
    failed: fn(&'static str) -> C,
) -> Result<(Runtime, RuntimeUse)>
where
    C: std::fmt::Display + Send + Sync + 'static,
{
    match download_runtime(wanted, cancelled, failed) {
        Err(error)
            if wanted == Runtime::Processor
                && !cancelled.load(Ordering::Acquire)
                && matches!(
                    Runtime::Graphics.status(),
                    ComponentStatus::Installed { .. }
                ) =>
        {
            crate::log_info!("[Components] using the installed runtime: {error:#}");
            let files = download_runtime(Runtime::Graphics, cancelled, failed)?;
            Ok((Runtime::Graphics, files))
        }
        files => Ok((wanted, files?)),
    }
}

fn download_runtime<C>(
    runtime: Runtime,
    cancelled: &Arc<AtomicBool>,
    failed: fn(&'static str) -> C,
) -> Result<RuntimeUse>
where
    C: std::fmt::Display + Send + Sync + 'static,
{
    let name = runtime.localized_name();
    let badge = DownloadProgressBadge::new(name);
    let files = local_asr::ensure_runtime(runtime, cancelled, |done, total| {
        badge.report(done, total);
    })
    .with_context(|| failed(name))?;
    badge.finish();
    Ok(files)
}

/// Where the worker looks for DLLs: the verified AI and VC runtimes, then System32, and
/// nothing inherited from this process.
fn search_path(runtime: &Path, vc: &Path, system32: &Path) -> Result<OsString> {
    Ok(std::env::join_paths([runtime, vc, system32])?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_finds_dlls_only_in_owned_and_system_folders() {
        let roots = [
            Path::new(r"C:\components\onnx"),
            Path::new(r"C:\components\vc"),
            Path::new(r"C:\Windows\System32"),
        ];
        let path = search_path(roots[0], roots[1], roots[2]).unwrap();
        assert_eq!(std::env::split_paths(&path).collect::<Vec<_>>(), roots);
    }
}
