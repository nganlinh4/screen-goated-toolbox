use super::*;

mod batch;
pub(super) mod replay;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PendingDelete {
    pub(super) entry: ResultHistoryEntry,
    artifact_file_identity: String,
}

impl PendingDelete {
    pub(super) fn new(entry: ResultHistoryEntry, artifact_file_identity: String) -> Self {
        Self {
            entry,
            artifact_file_identity,
        }
    }
}

fn pending_path(store: &ResultHistoryStore, path: &str) -> bool {
    if store.pending_deletes.is_empty() {
        return false;
    }
    let canonical = path_identity(path);
    let Ok(identity) = crate::overlay::creation_file_identity::from_path(Path::new(path)) else {
        return true;
    };
    store.pending_deletes.iter().any(|pending| {
        if canonical == path_identity(&pending.entry.output_path)
            || identity == pending.artifact_file_identity
        {
            return true;
        }
        match companion::checked_from_entry(&pending.entry) {
            Ok(Some(side)) => {
                canonical == path_identity(&side.path) || identity == side.file_identity
            }
            Ok(None) => false,
            Err(()) => true,
        }
    })
}

pub(super) fn pending_admission(store: &ResultHistoryStore, path: &str, metadata: &Value) -> bool {
    if pending_path(store, path) {
        return true;
    }
    if store.pending_deletes.is_empty() {
        return false;
    }
    match metadata.get("download") {
        None | Some(Value::Null) => false,
        Some(value) => value
            .get("path")
            .and_then(Value::as_str)
            .is_none_or(|side| pending_path(store, side)),
    }
}

pub(super) fn retention_pair(
    store: &ResultHistoryStore,
    entry: &ResultHistoryEntry,
) -> Option<PendingDelete> {
    let side = companion::checked_from_entry(entry).ok()??;
    let identity = store
        .delivery_identities
        .iter()
        .find(|identity| identity.tool == entry.tool && identity.entry_id == entry.id)?
        .artifact_file_identity
        .clone();
    let pending = PendingDelete {
        entry: entry.clone(),
        artifact_file_identity: identity,
    };
    let primary = owned_for_delete(
        &entry.output_path,
        entry.artifact_size_bytes,
        &entry.artifact_sha256,
        &pending.artifact_file_identity,
    )
    .ok()??;
    let secondary = owned_for_delete(
        &side.path,
        side.size_bytes,
        &side.sha256,
        &side.file_identity,
    )
    .ok()??;
    let reservation = ResultHistoryStore {
        pending_deletes: vec![pending.clone()],
        ..Default::default()
    };
    if store.entries.iter().any(|other| {
        other.id != entry.id && pending_admission(&reservation, &other.output_path, &other.metadata)
    }) {
        return None;
    }
    drop((primary, secondary));
    Some(pending)
}

fn confirmed_missing(path: &Path, error: &std::io::Error) -> bool {
    path.is_absolute()
        && error.kind() == std::io::ErrorKind::NotFound
        && path.parent().is_some_and(Path::is_dir)
}

fn owned_for_delete(
    path: &str,
    size: u64,
    digest: &str,
    identity: &str,
) -> Result<Option<std::fs::File>, ()> {
    let path = Path::new(path);
    if !path.is_absolute()
        || digest.len() != 64
        || !crate::overlay::creation_file_identity::valid(identity)
    {
        return Err(());
    }
    match std::fs::symlink_metadata(path) {
        Err(error) if confirmed_missing(path, &error) => return Ok(None),
        Err(_) => return Err(()),
        Ok(_) => {}
    }
    let file = crate::overlay::creation_delivery::publication::lock_owned_path(
        path,
        Some(identity),
        false,
        true,
    )
    .map_err(|_| ())?;
    let artifact = inspect_delivery_artifact(&path.to_string_lossy()).map_err(|_| ())?;
    if artifact.size_bytes != size
        || artifact.sha256 != digest
        || artifact.file_identity != identity
    {
        return Err(());
    }
    Ok(Some(file))
}

pub(super) fn reclaimable_primary(store: &ResultHistoryStore, entry: &ResultHistoryEntry) -> bool {
    let Some(identity) = store
        .delivery_identities
        .iter()
        .find(|identity| identity.tool == entry.tool && identity.entry_id == entry.id)
    else {
        return false;
    };
    let Ok(Some(_owned)) = owned_for_delete(
        &entry.output_path,
        entry.artifact_size_bytes,
        &entry.artifact_sha256,
        &identity.artifact_file_identity,
    ) else {
        return false;
    };
    let reservation = ResultHistoryStore {
        pending_deletes: vec![PendingDelete {
            entry: entry.clone(),
            artifact_file_identity: identity.artifact_file_identity.clone(),
        }],
        ..Default::default()
    };
    !store.entries.iter().any(|other| {
        other.id != entry.id && pending_admission(&reservation, &other.output_path, &other.metadata)
    })
}

#[cfg(test)]
pub(super) fn reconcile_pending_deletes(store: &mut ResultHistoryStore) -> bool {
    reconcile_pending_deletes_protected(store, &protected::ProtectedPaths::default())
}

pub(super) fn reconcile_pending_deletes_protected(
    store: &mut ResultHistoryStore,
    protected: &protected::ProtectedPaths,
) -> bool {
    let mut changed = false;
    for pending in std::mem::take(&mut store.pending_deletes) {
        if protected.conflicts_entry(&pending.entry).unwrap_or(true) {
            store.pending_deletes.push(pending);
            continue;
        }
        match replay::execute(&pending) {
            replay::Replay::Retry => store.pending_deletes.push(pending),
            replay::Replay::Deleted | replay::Replay::Restored(None) => changed = true,
            replay::Replay::Restored(Some(entry)) => {
                if !store
                    .entries
                    .iter()
                    .any(|other| other.tool == entry.tool && other.id == entry.id)
                {
                    store.entries.push(*entry);
                }
                changed = true;
            }
        }
    }
    if changed {
        retain_live_delivery_identities(store);
    }
    changed
}

#[derive(Default)]
pub(super) struct Outcome {
    removed: Vec<String>,
    failure: Option<CreationError>,
}

impl Outcome {
    // The history lock has been released before the caller takes any job locks.
    // Retire completed results even if a different file changed during replay.
    pub(super) fn notify(self, mut forget: impl FnMut(&str)) -> Result<usize, CreationError> {
        for path in &self.removed {
            forget(path);
        }
        match self.failure {
            Some(error) => Err(error),
            None => Ok(self.removed.len()),
        }
    }
}

#[cfg(test)]
pub(super) fn delete_at(path: &Path, tool: &str, id: &str) -> Result<(), CreationError> {
    delete_at_protected(path, tool, Some(id), &protected::ProtectedPaths::default())?
        .notify(|_| {})
        .map(|_| ())
}

pub(super) fn delete_at_protected(
    path: &Path,
    tool: &str,
    id: Option<&str>,
    protected: &protected::ProtectedPaths,
) -> Result<Outcome, CreationError> {
    batch::delete(path, tool, id, protected)
}

pub(super) fn lock_recorded_artifact(
    store: &ResultHistoryStore,
    index: usize,
) -> Result<std::fs::File, String> {
    let entry = &store.entries[index];
    let identity = store
        .delivery_identities
        .iter()
        .find(|identity| identity.tool == entry.tool && identity.entry_id == entry.id)
        .map(|identity| identity.artifact_file_identity.as_str())
        .filter(|identity| crate::overlay::creation_file_identity::valid(identity))
        .ok_or_else(|| "Result ownership cannot be verified.".to_string())?;
    if entry.artifact_sha256.len() != 64 {
        return Err("Result ownership cannot be verified.".to_string());
    }
    let file = crate::overlay::creation_delivery::publication::lock_owned_path(
        Path::new(&entry.output_path),
        Some(identity),
        false,
        true,
    )?;
    let artifact = inspect_delivery_artifact(&entry.output_path)?;
    if artifact.file_identity != identity
        || artifact.size_bytes != entry.artifact_size_bytes
        || artifact.sha256 != entry.artifact_sha256
    {
        return Err("Result file changed since it was recorded.".to_string());
    }
    Ok(file)
}

#[cfg(test)]
pub(super) fn delete_all_at(path: &Path, tool: &str) -> Result<usize, CreationError> {
    delete_at_protected(path, tool, None, &protected::ProtectedPaths::default())?.notify(|_| {})
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod batch_tests;
