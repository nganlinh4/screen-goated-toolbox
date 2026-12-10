//! Files the page may use outside the managed media roots, each remembered by
//! final path and file identity, so a different file later placed at the same
//! path is never trusted. The set is bounded (the oldest are forgotten first)
//! and, for outputs, persisted atomically so earlier results stay usable after
//! a worker restart.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::confined_open::OpenedFile;
use crate::overlay::creation_file_identity;

const STORE_VERSION: u32 = 1;

/// One remembered file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct FileKey {
    pub(super) path: PathBuf,
    pub(super) identity: String,
}

impl FileKey {
    pub(super) fn of(opened: &OpenedFile) -> Self {
        Self {
            path: opened.path.clone(),
            identity: opened.identity.clone(),
        }
    }

    /// The file is still at its path and is still the same file.
    fn is_current(&self) -> bool {
        creation_file_identity::valid(&self.identity)
            && creation_file_identity::from_path(&self.path).is_ok_and(|id| id == self.identity)
    }
}

#[derive(Serialize, Deserialize)]
struct StoredKeys<'a> {
    version: u32,
    files: Cow<'a, [FileKey]>,
}

pub(super) struct FileKeys {
    keys: Vec<FileKey>,
    limit: usize,
    store: Option<PathBuf>,
}

impl FileKeys {
    pub(super) fn in_memory(limit: usize) -> Self {
        Self {
            keys: Vec::new(),
            limit,
            store: None,
        }
    }

    /// Loads the set saved at `store`, dropping files that are gone or were
    /// replaced since. An unreadable or foreign store starts empty.
    pub(super) fn persisted(store: PathBuf, limit: usize) -> Self {
        let saved = fs::read(&store)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<StoredKeys>(&bytes).ok())
            .filter(|stored| stored.version == STORE_VERSION)
            .map(|stored| stored.files.into_owned())
            .unwrap_or_default();
        let saved_count = saved.len();
        let mut set = Self {
            keys: saved.into_iter().filter(FileKey::is_current).collect(),
            limit,
            store: Some(store),
        };
        set.forget_oldest();
        if set.keys.len() != saved_count {
            set.save();
        }
        set
    }

    fn forget_oldest(&mut self) {
        let excess = self.keys.len().saturating_sub(self.limit);
        self.keys.drain(..excess);
    }

    /// Whether `key` is remembered. A remembered path that now holds another
    /// file is forgotten.
    pub(super) fn contains(&mut self, key: &FileKey) -> bool {
        let Some(index) = self.keys.iter().position(|known| known.path == key.path) else {
            return false;
        };
        if self.keys[index].identity == key.identity {
            return true;
        }
        self.keys.remove(index);
        self.save();
        false
    }

    pub(super) fn insert(&mut self, key: FileKey) {
        self.keys.retain(|known| known.path != key.path);
        self.keys.push(key);
        self.forget_oldest();
        self.save();
    }

    /// Follows a remembered file to its new location after a rename or move.
    pub(super) fn transfer(&mut self, from: &Path, to: FileKey) {
        let before = self.keys.len();
        self.keys.retain(|known| known.path != from);
        if self.keys.len() != before {
            self.insert(to);
        }
    }

    fn save(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let document = StoredKeys {
            version: STORE_VERSION,
            files: Cow::Borrowed(&self.keys),
        };
        let written = store
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| crate::atomic_json::write_json_atomic(store, &document));
        if let Err(error) = written {
            crate::log_info!("[ScreenRecord] could not save the recorder output record: {error}");
        }
    }
}
