use image::{ImageBuffer, Rgba};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum HistoryType {
    Image,
    Audio,
    Text,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HistoryItem {
    pub id: i64,
    pub timestamp: String,
    pub item_type: HistoryType,
    pub text: String,
    pub media_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    media_proof: Option<MediaProof>,
}

impl HistoryItem {
    pub(crate) fn matches_query(&self, lowercase_query: &str) -> bool {
        lowercase_query.is_empty()
            || self.text.to_lowercase().contains(lowercase_query)
            || self.timestamp.contains(lowercase_query)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct MediaProof {
    file_identity: String,
    bytes: u64,
    sha256: String,
}

#[derive(Clone)]
struct MediaRef {
    filename: String,
    item_type: HistoryType,
    proof: Option<MediaProof>,
}

impl From<&HistoryItem> for MediaRef {
    fn from(item: &HistoryItem) -> Self {
        Self {
            filename: item.media_path.clone(),
            item_type: item.item_type.clone(),
            proof: item.media_proof.clone(),
        }
    }
}

enum HistoryAction {
    SaveImage {
        img: ImageBuffer<Rgba<u8>, Vec<u8>>,
        text: String,
        cancel_token: Option<Arc<crate::overlay::result::ChainCancelToken>>,
        clear_epoch: u64,
    },
    SaveAudio {
        wav_data: Arc<[u8]>,
        text: String,
        cancel_token: Option<Arc<crate::overlay::result::ChainCancelToken>>,
        clear_epoch: u64,
    },
    SaveText {
        result_text: String,
        input_text: String,
        cancel_token: Option<Arc<crate::overlay::result::ChainCancelToken>>,
        clear_epoch: u64,
    },
    Delete {
        item: HistoryItem,
    },
    ClearAll(Option<Sender<bool>>),
    Prune(usize),
}

/// An open admitted against the committed snapshot, not yet checked on disk.
pub(crate) struct MediaOpen {
    path: PathBuf,
    proof: Option<MediaProof>,
}

impl MediaOpen {
    /// Confirms a proved file is still the object history wrote and holds it,
    /// refusing writers, deletion and renames, until the launch. Legacy media
    /// without a proof cannot be checked and opens by name.
    pub(crate) fn verify(self) -> std::io::Result<VerifiedMedia> {
        let held = match &self.proof {
            Some(proof) => Some(worker::hold_verified_media(&self.path, proof)?),
            None => None,
        };
        Ok(VerifiedMedia {
            path: self.path,
            _held: held,
        })
    }
}

/// Media checked for opening. The shell receives a name, so the hold covers
/// the check through the launch call; a viewer reads the file after that.
pub(crate) struct VerifiedMedia {
    path: PathBuf,
    _held: Option<std::fs::File>,
}

impl VerifiedMedia {
    pub(crate) fn launch(self) -> std::io::Result<()> {
        open::that(&self.path)
    }
}

pub struct HistoryManager {
    tx: Sender<HistoryAction>,
    items: Arc<Mutex<Vec<HistoryItem>>>,
    persistence_failed: Arc<AtomicBool>,
    load_failed: bool,
    submission: Mutex<()>,
    clear_epoch: Arc<AtomicU64>,
}

mod media_names;
mod worker;

use media_names::history_media_name_matches;

impl HistoryManager {
    pub fn new(max_items: usize) -> Self {
        let (_, db_path, media_dir) = get_paths();
        Self::new_with_paths(max_items, db_path, media_dir)
    }

    #[cfg(test)]
    pub(crate) fn for_preview(root: &crate::paths::TestTempDir) -> Self {
        Self::new_with_paths(50, root.join("history.json"), root.join("history_media"))
    }

    fn new_with_paths(max_items: usize, db_path: PathBuf, media_dir: PathBuf) -> Self {
        let (tx, rx) = channel();
        let (initial_items, load_failed) = match load_items(&db_path) {
            Ok(items) => (items, false),
            Err(error) => {
                crate::log_info!("[history] failed to load history db: {:?}", error.kind());
                (Vec::new(), true)
            }
        };
        let items = Arc::new(Mutex::new(initial_items));
        let clear_epoch = Arc::new(AtomicU64::new(0));
        let persistence_failed = Arc::new(AtomicBool::new(load_failed));
        if load_failed {
            drop(rx);
        } else {
            let worker_items = items.clone();
            let worker_epoch = clear_epoch.clone();
            let worker_failed = persistence_failed.clone();
            crate::bg_thread::spawn(move || {
                worker::process_queue(
                    rx,
                    worker_items,
                    max_items.clamp(10, 200),
                    worker_epoch,
                    worker_failed,
                    db_path,
                    media_dir,
                )
            });
        }
        Self {
            tx,
            items,
            persistence_failed,
            load_failed,
            submission: Mutex::new(()),
            clear_epoch,
        }
    }

    /// Identifies the published list without copying it, so a view can reuse
    /// what it derived from the last snapshot until the list changes.
    pub(crate) fn content_key_and_count(&self) -> (u64, usize) {
        use std::hash::{Hash, Hasher};
        let items = self.items.lock().unwrap_or_else(|error| error.into_inner());
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        items.len().hash(&mut hasher);
        for item in items.iter() {
            (item.id, item.text.len(), item.media_path.len()).hash(&mut hasher);
        }
        (hasher.finish(), items.len())
    }

    pub fn snapshot(&self) -> Vec<HistoryItem> {
        self.items
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Admits an open of `item`'s media against the current committed
    /// snapshot. This is cheap and holds the state lock only for the lookup;
    /// the file itself is checked by [`MediaOpen::verify`], off the UI thread.
    pub(crate) fn media_open_for(&self, directory: &Path, item: &HistoryItem) -> Option<MediaOpen> {
        if self.persistence_failed()
            || !history_media_name_matches(&item.item_type, &item.media_path)
        {
            return None;
        }
        let items = self.items.lock().unwrap_or_else(|error| error.into_inner());
        let mut matches = items.iter().filter(|current| current.id == item.id);
        if matches.next() != Some(item) || matches.next().is_some() {
            return None;
        }
        Some(MediaOpen {
            path: directory.join(&item.media_path),
            proof: item.media_proof.clone(),
        })
    }

    pub fn persistence_failed(&self) -> bool {
        self.persistence_failed.load(Ordering::Acquire)
    }

    pub fn load_failed(&self) -> bool {
        self.load_failed
    }

    fn enqueue_save(&self, make: impl FnOnce(u64) -> HistoryAction) {
        let _submission = self
            .submission
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self
            .tx
            .send(make(self.clear_epoch.load(Ordering::Acquire)))
            .is_err()
        {
            self.persistence_failed.store(true, Ordering::Release);
            drop(_submission);
            notify_ui();
        }
    }

    pub(crate) fn save_image_cancellable(
        &self,
        img: ImageBuffer<Rgba<u8>, Vec<u8>>,
        text: String,
        token: Arc<crate::overlay::result::ChainCancelToken>,
    ) {
        self.enqueue_save(|clear_epoch| HistoryAction::SaveImage {
            img,
            text,
            cancel_token: Some(token),
            clear_epoch,
        });
    }

    pub fn save_audio(&self, wav_data: Vec<u8>, text: String) {
        self.enqueue_save(|clear_epoch| HistoryAction::SaveAudio {
            wav_data: wav_data.into(),
            text,
            cancel_token: None,
            clear_epoch,
        });
    }

    pub(crate) fn save_audio_shared_cancellable(
        &self,
        wav_data: Arc<[u8]>,
        text: String,
        cancel_token: Arc<crate::overlay::result::ChainCancelToken>,
    ) {
        self.enqueue_save(|clear_epoch| HistoryAction::SaveAudio {
            wav_data,
            text,
            cancel_token: Some(cancel_token),
            clear_epoch,
        });
    }

    pub(crate) fn save_text_cancellable(
        &self,
        result_text: String,
        input_text: String,
        token: Arc<crate::overlay::result::ChainCancelToken>,
    ) {
        if !result_text.trim().is_empty() {
            self.enqueue_save(|clear_epoch| HistoryAction::SaveText {
                result_text,
                input_text,
                cancel_token: Some(token),
                clear_epoch,
            });
        }
    }

    pub fn delete(&self, id: i64) {
        let _submission = self
            .submission
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let items = self.items.lock().unwrap_or_else(|error| error.into_inner());
        let mut matches = items.iter().filter(|item| item.id == id);
        let Some(item) = matches.next().cloned() else {
            return;
        };
        let ambiguous = matches.next().is_some();
        drop(matches);
        drop(items);
        if ambiguous {
            self.persistence_failed.store(true, Ordering::Release);
            drop(_submission);
            notify_ui();
            return;
        }
        if self.tx.send(HistoryAction::Delete { item }).is_err() {
            self.persistence_failed.store(true, Ordering::Release);
            drop(_submission);
            notify_ui();
        }
    }

    pub fn clear_all(&self) {
        self.request_clear(None);
    }

    /// A restart must not overtake a committed clear or its media cleanup.
    pub(crate) fn clear_for_reset(&self) -> bool {
        let (tx, rx) = channel();
        self.request_clear(Some(tx));
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .unwrap_or(false)
    }

    fn request_clear(&self, completion: Option<Sender<bool>>) {
        let _submission = self
            .submission
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(next) = self.clear_epoch.load(Ordering::Acquire).checked_add(1) else {
            self.persistence_failed.store(true, Ordering::Release);
            drop(_submission);
            notify_ui();
            return;
        };
        if self.tx.send(HistoryAction::ClearAll(completion)).is_ok() {
            self.clear_epoch.store(next, Ordering::Release);
        } else {
            self.persistence_failed.store(true, Ordering::Release);
            drop(_submission);
            notify_ui();
        }
    }

    pub fn request_prune(&self, limit: usize) {
        let _submission = self
            .submission
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self
            .tx
            .send(HistoryAction::Prune(limit.clamp(10, 200)))
            .is_err()
        {
            self.persistence_failed.store(true, Ordering::Release);
            drop(_submission);
            notify_ui();
        }
    }
}

fn get_paths() -> (PathBuf, PathBuf, PathBuf) {
    let config_dir = crate::paths::app_runtime_config_dir();
    let media_dir = config_dir.join("history_media");
    let db_path = config_dir.join("history.json");
    let _ = fs::create_dir_all(&media_dir);
    (config_dir, db_path, media_dir)
}

fn load_items(path: &Path) -> std::io::Result<Vec<HistoryItem>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    serde_json::from_reader(file)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

fn save_db_at(path: &Path, items: &[HistoryItem]) -> bool {
    if let Err(error) = crate::atomic_json::write_json_atomic(path, &items) {
        crate::log_info!("[history] failed to save history db: {error}");
        false
    } else {
        true
    }
}

fn notify_ui() {
    let context = crate::gui::GUI_CONTEXT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    if let Some(context) = context {
        context.request_repaint();
    }
}

fn run_history_action(
    token: Option<Arc<crate::overlay::result::ChainCancelToken>>,
    commit: impl FnOnce(),
) {
    if let Some(token) = token {
        let _ = token.run_if_active(commit);
    } else {
        commit();
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[test]
    fn media_open_requires_one_unchanged_current_item() {
        let item = HistoryItem {
            id: 7,
            timestamp: String::new(),
            item_type: HistoryType::Text,
            text: "current".into(),
            media_path: "source.txt".into(),
            media_proof: None,
        };
        let (tx, _rx) = channel();
        let history = HistoryManager {
            tx,
            items: Arc::new(Mutex::new(vec![item.clone()])),
            persistence_failed: Arc::new(AtomicBool::new(false)),
            load_failed: false,
            submission: Mutex::new(()),
            clear_epoch: Arc::new(AtomicU64::new(0)),
        };
        let directory = Path::new("history_media");
        let admitted = |item: &HistoryItem| {
            history
                .media_open_for(directory, item)
                .map(|open| open.path)
        };
        assert_eq!(admitted(&item), Some(directory.join("source.txt")));
        let mut stale = item.clone();
        stale.text = "stale".into();
        assert_eq!(admitted(&stale), None);
        let mut executable = item.clone();
        executable.media_path = "source.txt.exe".into();
        *history.items.lock().unwrap() = vec![executable.clone()];
        assert_eq!(admitted(&executable), None);
        *history.items.lock().unwrap() = vec![item.clone()];
        history.items.lock().unwrap().push(stale);
        assert_eq!(admitted(&item), None);
        history.items.lock().unwrap().pop();
        history.persistence_failed.store(true, Ordering::Release);
        assert_eq!(admitted(&item), None);
    }

    #[test]
    fn cancelled_queued_action_is_not_committed() {
        let token = crate::overlay::result::ChainCancelToken::new();
        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(token.clone()).unwrap();
        token.cancel();
        let mut committed = false;
        run_history_action(Some(receiver.recv().unwrap()), || committed = true);
        assert!(!committed);
    }

    #[test]
    fn clear_orders_queued_saves_without_changing_committed_cache() {
        let (tx, rx) = channel();
        let items = Arc::new(Mutex::new(vec![HistoryItem {
            id: 1,
            timestamp: String::new(),
            item_type: HistoryType::Image,
            text: String::new(),
            media_path: "old.png".into(),
            media_proof: None,
        }]));
        let history = HistoryManager {
            tx,
            items: items.clone(),
            persistence_failed: Arc::new(AtomicBool::new(false)),
            load_failed: false,
            submission: Mutex::new(()),
            clear_epoch: Arc::new(AtomicU64::new(0)),
        };
        history.save_audio(vec![1], "before".into());
        history.clear_all();
        history.save_audio(vec![2], "after".into());
        assert_eq!(items.lock().unwrap().len(), 1);
        assert!(matches!(
            rx.recv().unwrap(),
            HistoryAction::SaveAudio { clear_epoch: 0, .. }
        ));
        assert!(matches!(rx.recv().unwrap(), HistoryAction::ClearAll(None)));
        assert!(matches!(
            rx.recv().unwrap(),
            HistoryAction::SaveAudio { clear_epoch: 1, .. }
        ));
    }
}
