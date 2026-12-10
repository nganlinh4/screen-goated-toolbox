//! Deletes superseded versions after an update. The current version and the
//! most recently published previous one (the rollback target) stay.
//!
//! ```text
//!  verified publish ──► record {id: version} ──► background worker
//!  last lease ends ───► wake                       │
//!  startup ───────────► record backlog, resume ────┤
//!                                                  ▼
//!   registry guard ─► removal pending? ──yes──► drop record (removal owns it)
//!                  ─► exclusive reservation? ─no─► retry later (leased, in use)
//!                  ─► keep current + newest previous, skip unverifiable receipts
//!                  ─► removal::remove_superseded_version (receipt-verified,
//!                     modified files kept) ─► transient error: retry later
//!                  ─► clear record
//! ```

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Result, bail};

use super::receipt::{ComponentReceipt, RECEIPT_NAME, is_reparse_point};
use super::removal;

mod intents;
#[cfg(test)]
mod tests;

const MIN_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(30);
/// Version folders one pass inspects when choosing what to keep.
const MAX_VERSION_SCAN: usize = 256;

#[derive(Debug, PartialEq, Eq)]
enum Pass {
    /// Nothing is left to prune for the recorded version.
    Done,
    /// The component is leased, in use or being changed; try again later.
    Busy,
    /// Superseded versions remain past this pass's bound.
    More,
}

struct Due {
    next: Instant,
    delay: Duration,
    /// Bumped by every schedule, so a pass that started earlier cannot retire
    /// a newer request.
    generation: u64,
}

#[derive(Default)]
struct Worker {
    due: HashMap<String, Due>,
    running: bool,
}

static WORKER: LazyLock<(Mutex<Worker>, Condvar)> =
    LazyLock::new(|| (Mutex::new(Worker::default()), Condvar::new()));

/// Records that `version` of `id` was just published and verified, then prunes
/// its superseded versions off the calling thread once nothing uses them.
pub(super) fn schedule(id: &str, version: &str) {
    match intents::record(id, version) {
        Ok(()) => queue(id),
        Err(error) => {
            crate::log_info!("[Components] could not schedule pruning of {id}: {error:#}")
        }
    }
}

/// Retries a waiting prune now that the last local lease of `id` ended.
pub(super) fn wake(id: &str) {
    let (_, signal) = &*WORKER;
    let mut worker = lock_worker();
    if let Some(due) = worker.due.get_mut(id) {
        due.next = Instant::now();
        due.delay = MIN_RETRY;
        signal.notify_all();
    }
}

/// Continues prunes that an earlier run recorded but did not finish, after
/// recording the backlog that updates left before pruning existed.
pub(super) fn resume_recorded() {
    if let Err(error) = record_backlog() {
        crate::log_info!("[Components] could not check for superseded versions: {error:#}");
    }
    match intents::list() {
        Ok(ids) => ids.iter().for_each(|id| queue(id)),
        Err(error) => crate::log_info!("[Components] could not resume pruning: {error:#}"),
    }
}

/// Builds before pruning kept every superseded version. A component holding
/// more than a current version and its rollback target, with no prune already
/// recorded and no removal pending, gets a prune recorded against its newest
/// verifiable version: the one its last update published. Leased versions
/// and unverifiable folders stay, exactly as after a publish.
fn record_backlog() -> Result<()> {
    let root = super::components_root();
    let Some(metadata) = removal::metadata_if_present(&root)? else {
        return Ok(());
    };
    if !metadata.is_dir() || is_reparse_point(&metadata) {
        return Ok(());
    }
    let recorded = intents::list()?;
    let pending = super::pending::list()?;
    let (components, _) = removal::directories_up_to(&root, MAX_VERSION_SCAN)?;
    for component_root in components {
        let Some(id) = component_root.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if recorded.iter().chain(&pending).any(|known| known == id) {
            continue;
        }
        if let Some(version) = backlog_version(id, &component_root) {
            intents::record(id, &version)?;
        }
    }
    Ok(())
}

/// The newest verifiable version of a component that keeps more version
/// folders than pruning would leave, or `None` when nothing is superseded.
fn backlog_version(id: &str, component_root: &Path) -> Option<String> {
    let (versions, truncated) =
        removal::directories_up_to(component_root, MAX_VERSION_SCAN).ok()?;
    if versions.len() <= 2 && !truncated {
        return None;
    }
    versions
        .iter()
        .filter_map(|directory| {
            let name = directory.file_name()?.to_str()?;
            let published = published_at(directory, id, name).ok()?;
            Some((published, name.to_string()))
        })
        .max()
        .map(|(_, version)| version)
}

fn queue(id: &str) {
    let (_, signal) = &*WORKER;
    let mut worker = lock_worker();
    let due = worker.due.entry(id.to_string()).or_insert(Due {
        next: Instant::now(),
        delay: MIN_RETRY,
        generation: 0,
    });
    due.next = Instant::now();
    due.generation += 1;
    signal.notify_all();
    if !worker.running {
        worker.running = true;
        drop(worker);
        let spawned = std::thread::Builder::new()
            .name("sgt-component-prune".into())
            .spawn(run_worker);
        if let Err(error) = spawned {
            lock_worker().running = false;
            crate::log_info!("[Components] pruning did not start: {error}");
        }
    }
}

fn lock_worker() -> MutexGuard<'static, Worker> {
    WORKER.0.lock().unwrap_or_else(|error| error.into_inner())
}

fn run_worker() {
    let (_, signal) = &*WORKER;
    let mut worker = lock_worker();
    loop {
        let now = Instant::now();
        let Some(earliest) = worker.due.values().map(|due| due.next).min() else {
            worker.running = false;
            return;
        };
        let ready = worker
            .due
            .iter()
            .find(|(_, due)| due.next <= now)
            .map(|(id, due)| (id.clone(), due.generation));
        let Some((id, generation)) = ready else {
            worker = signal
                .wait_timeout(worker, earliest.saturating_duration_since(now))
                .unwrap_or_else(|error| error.into_inner())
                .0;
            continue;
        };
        drop(worker);
        let pass = attempt(&id);
        worker = lock_worker();
        let finished = matches!(pass, Pass::Done)
            && worker
                .due
                .get(&id)
                .is_some_and(|due| due.generation == generation);
        if finished {
            worker.due.remove(&id);
        } else if let Some(due) = worker.due.get_mut(&id) {
            if matches!(pass, Pass::Busy) {
                due.next = Instant::now() + due.delay;
                due.delay = (due.delay * 2).min(MAX_RETRY);
            } else {
                due.next = Instant::now();
                due.delay = MIN_RETRY;
            }
        }
    }
}

fn attempt(id: &str) -> Pass {
    prune_pass(id).unwrap_or_else(|error| {
        crate::log_info!("[Components] pruning {id} will retry: {error:#}");
        Pass::Busy
    })
}

/// One bounded pass under the registry guard. Errors are transient: the
/// record stays and a later pass retries.
fn prune_pass(id: &str) -> Result<Pass> {
    let _mutation = super::acquire_mutation_guard()?;
    let Some(current) = intents::get(id)? else {
        return Ok(Pass::Done);
    };
    if super::pending::list()?.iter().any(|pending| pending == id) {
        // The pending removal deletes every version through the same path.
        intents::clear(id, &current)?;
        return Ok(Pass::Done);
    }
    // No lease in any process, no install or repair in progress; new leases
    // wait on the registry guard until this pass ends.
    let Ok(_exclusive) = super::lease::reserve_exclusive_mutation(id) else {
        return Ok(Pass::Busy);
    };
    match prune_reserved(id, &current) {
        Ok(Pass::More) => return Ok(Pass::More),
        Ok(_) => {}
        Err(error) if removal::is_transient(&error) => return Err(error),
        Err(error) => {
            crate::log_info!("[Components] stopped pruning {id}; its files stay: {error:#}");
        }
    }
    intents::clear(id, &current)?;
    Ok(Pass::Done)
}

fn prune_reserved(id: &str, current: &str) -> Result<Pass> {
    let component_root = super::components_root().join(id);
    let Some(metadata) = removal::metadata_if_present(&component_root)? else {
        return Ok(Pass::Done);
    };
    if !metadata.is_dir() || is_reparse_point(&metadata) {
        bail!("component root is not a regular directory");
    }
    let (directories, truncated) = removal::directories_up_to(&component_root, MAX_VERSION_SCAN)?;
    let Some(superseded) = superseded_versions(id, current, &directories) else {
        crate::log_info!(
            "[Components] kept every {id} version: the published {current} could not be verified"
        );
        return Ok(Pass::Done);
    };
    let mut pruned = 0_usize;
    for version_root in superseded.iter().take(removal::MAX_VERSIONS_PER_REMOVAL) {
        let kept = removal::remove_superseded_version(id, version_root)?;
        if kept.is_empty() {
            pruned += 1;
            crate::log_info!("[Components] pruned {}", version_root.display());
        } else {
            crate::log_info!(
                "[Components] kept {} path(s) of superseded {}",
                kept.len(),
                version_root.display()
            );
        }
    }
    let remaining = superseded.len() > removal::MAX_VERSIONS_PER_REMOVAL || truncated;
    // Another pass only helps when this one made progress.
    Ok(if remaining && pruned > 0 {
        Pass::More
    } else {
        Pass::Done
    })
}

/// Superseded version folders, oldest first, or `None` while the published
/// `current` version is not verifiable. Only folders whose receipt names this
/// component and version are candidates; the newest of them by publish time
/// (its receipt's write time) is the rollback target and stays.
fn superseded_versions(id: &str, current: &str, directories: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let mut current_verified = false;
    let mut previous = Vec::new();
    for directory in directories {
        let Some(name) = directory.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        match published_at(directory, id, name) {
            Ok(_) if name == current => current_verified = true,
            Ok(published) => previous.push((published, name, directory)),
            Err(error) => crate::log_info!(
                "[Components] not pruning {}: {error:#}",
                directory.display()
            ),
        }
    }
    if !current_verified {
        return None;
    }
    previous.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| right.1.cmp(left.1)));
    Some(
        previous
            .into_iter()
            .skip(1)
            .rev()
            .map(|(_, _, directory)| directory.clone())
            .collect(),
    )
}

fn published_at(version_root: &Path, id: &str, version: &str) -> Result<SystemTime> {
    let mut file = super::native_file::open_regular(&version_root.join(RECEIPT_NAME))?;
    let (receipt, _) = ComponentReceipt::read_with_body(&mut file)?;
    if receipt.id != id || receipt.version != version {
        bail!("its receipt names another component or version");
    }
    Ok(file.metadata()?.modified()?)
}
