//! Validate the complete selection before publishing one durable deletion journal.
use std::collections::{HashMap, HashSet};

use super::*;

const SHARED: &str = "Result files are shared by another history entry.";

#[derive(Default)]
struct Files {
    paths: HashSet<String>,
    identities: HashSet<String>,
}

impl Files {
    fn claim(&mut self, path: &str, identity: &str) -> Result<(), CreationError> {
        if !self.paths.insert(path_identity(path)) || !self.identities.insert(identity.to_owned()) {
            return Err(SHARED.into());
        }
        Ok(())
    }

    fn conflicts(&self, path: &str) -> bool {
        if self.paths.contains(&path_identity(path)) {
            return true;
        }
        let path = Path::new(path);
        match crate::overlay::creation_file_identity::from_path(path) {
            Ok(identity) => self.identities.contains(&identity),
            Err(_) => !matches!(std::fs::symlink_metadata(path),
                Err(error) if confirmed_missing(path, &error)),
        }
    }

    fn overlaps_pending(&self, pending: &PendingDelete) -> bool {
        self.paths
            .contains(&path_identity(&pending.entry.output_path))
            || self.identities.contains(&pending.artifact_file_identity)
            || match companion::checked_from_entry(&pending.entry) {
                Ok(Some(side)) => {
                    self.paths.contains(&path_identity(&side.path))
                        || self.identities.contains(&side.file_identity)
                }
                Ok(None) => false,
                Err(()) => true,
            }
    }

    fn shared(&self, other: &ResultHistoryEntry) -> bool {
        self.conflicts(&other.output_path)
            || match other.metadata.get("download") {
                None | Some(Value::Null) => false,
                Some(side) => side
                    .get("path")
                    .and_then(Value::as_str)
                    .is_none_or(|path| self.conflicts(path)),
            }
    }

    fn verify(&mut self, entry: &ResultHistoryEntry, identity: &str) -> Result<(), CreationError> {
        self.claim(&entry.output_path, identity)?;
        let primary = owned_for_delete(
            &entry.output_path,
            entry.artifact_size_bytes,
            &entry.artifact_sha256,
            identity,
        )
        .map_err(|_| "Result file is unavailable or changed.".to_string())?;
        if let Some(side) = companion::checked_from_entry(entry)
            .map_err(|_| "Result companion ownership cannot be verified.".to_string())?
        {
            self.claim(&side.path, &side.file_identity)?;
            let _side = companion::lock_for_entry(entry)?;
        }
        drop(primary);
        Ok(())
    }
}

pub(super) struct Selection {
    targets: Vec<(String, String)>,
    has_files: bool,
}

impl Selection {
    pub(super) fn outcome(self, store: &ResultHistoryStore, tool: &str) -> Outcome {
        let active = store
            .entries
            .iter()
            .filter(|entry| entry.tool == tool)
            .map(|entry| entry.id.as_str())
            .collect::<HashSet<_>>();
        let pending = store
            .pending_deletes
            .iter()
            .map(|pending| &pending.entry)
            .filter(|entry| entry.tool == tool)
            .map(|entry| entry.id.as_str())
            .collect::<HashSet<_>>();
        let mut outcome = Outcome::default();
        for (id, path) in self.targets {
            if pending.contains(id.as_str()) {
                outcome.failure = Some(rename::busy("Result deletion is awaiting recovery."));
            } else if active.contains(id.as_str()) {
                outcome
                    .failure
                    .get_or_insert_with(|| "Result file changed during deletion.".into());
            } else {
                outcome.removed.push(path);
            }
        }
        outcome
    }
}

/// Only the selected tool's proved files enter the journal. Legacy entries
/// without a proof can leave the list but never authorize removing a file.
pub(super) fn prepare(
    store: &mut ResultHistoryStore,
    tool: &str,
    id: Option<&str>,
    protected: &protected::ProtectedPaths,
) -> Result<Selection, CreationError> {
    let selected =
        |entry: &ResultHistoryEntry| entry.tool == tool && id.is_none_or(|id| entry.id == id);
    if store
        .pending_renames
        .iter()
        .any(|rename| rename.tool == tool && id.is_none_or(|id| rename.entry_id == id))
    {
        return Err(rename::busy("Result rename is awaiting recovery."));
    }
    let mut ids = HashSet::new();
    let mut targets = Vec::new();
    for entry in store.entries.iter().filter(|entry| selected(entry)) {
        if !ids.insert(entry.id.as_str()) {
            return Err("Result history contains duplicate entries.".into());
        }
        if protected.conflicts_entry(entry)? {
            return Err(rename::busy("Result is in use by a pending delivery."));
        }
        targets.push((entry.id.clone(), entry.output_path.clone()));
    }
    if targets.is_empty() && id.is_some() {
        return Err(CreationError::new(
            ErrorCode::ResultMissing,
            "Result is no longer in history.",
        ));
    }
    let mut proofs = HashMap::new();
    for proof in &store.delivery_identities {
        if proof.tool == tool
            && ids.contains(proof.entry_id.as_str())
            && crate::overlay::creation_file_identity::valid(&proof.artifact_file_identity)
            && let Some(previous) = proofs.insert(
                proof.entry_id.as_str(),
                proof.artifact_file_identity.as_str(),
            )
            && previous != proof.artifact_file_identity
        {
            return Err("Result ownership is ambiguous.".into());
        }
    }

    let mut files = Files::default();
    let mut verified = HashMap::new();
    for (index, entry) in store.entries.iter().enumerate() {
        if selected(entry)
            && entry.artifact_sha256.len() == 64
            && let Some(identity) = proofs.get(entry.id.as_str())
        {
            files.verify(entry, identity)?;
            verified.insert(index, (*identity).to_owned());
        }
    }

    // Resolve every retained reference once, including companion aliases.
    let has_files = !verified.is_empty();
    if has_files
        && store
            .entries
            .iter()
            .enumerate()
            .any(|(index, entry)| !verified.contains_key(&index) && files.shared(entry))
    {
        return Err(SHARED.into());
    }
    if store.pending_deletes.iter().any(|pending| {
        (pending.entry.tool == tool && ids.contains(pending.entry.id.as_str()))
            || (has_files && files.overlaps_pending(pending))
    }) {
        return Err(rename::busy("Result deletion is awaiting recovery."));
    }

    let entries = std::mem::take(&mut store.entries);
    for (index, entry) in entries.into_iter().enumerate() {
        if let Some(identity) = verified.remove(&index) {
            store
                .pending_deletes
                .push(PendingDelete::new(entry, identity));
        } else if !selected(&entry) {
            store.entries.push(entry);
        }
    }
    retain_live_delivery_identities(store);
    Ok(Selection { targets, has_files })
}

pub(super) fn delete(
    path: &Path,
    tool: &str,
    id: Option<&str>,
    protected: &protected::ProtectedPaths,
) -> Result<Outcome, CreationError> {
    validate_tool(tool)?;
    let mut store = load_store(path)?;
    if reconcile_pending_renames(&mut store, protected) {
        save_store(path, &store)?;
    }
    let selection = prepare(&mut store, tool, id, protected)?;
    if selection.targets.is_empty() {
        return Ok(Outcome::default());
    }
    // No files can be changed until the complete intent is durable.
    save_store(path, &store)?;
    let changed = selection.has_files && reconcile_pending_deletes_protected(&mut store, protected);
    let mut outcome = selection.outcome(&store, tool);
    if changed && let Err(error) = save_store(path, &store) {
        // The original journal is still recoverable even when this write fails.
        outcome.failure = Some(error.into());
    }
    Ok(outcome)
}
