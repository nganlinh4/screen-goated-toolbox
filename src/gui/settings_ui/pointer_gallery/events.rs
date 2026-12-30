//! Worker-lifecycle and state-reconciliation handlers for [`PointerGallery`].
//!
//! Extension `impl` block (mirroring `pointer_size.rs`) that keeps the render
//! method in `mod.rs` focused on UI. These methods own the background download
//! worker lifecycle, drain its events, reconcile collection status against the
//! on-disk file set, and apply a downloaded collection.

use super::apply_worker::{ApplyRequest, ApplyTarget};
use super::backend::{collection_specs, expected_file_count, is_complete_files};
use super::worker::run_preload_worker;
use super::{CollectionState, CollectionStatus, GalleryEvent, PointerGallery};
use eframe::egui;
use std::collections::HashMap;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

impl PointerGallery {
    pub(super) fn ensure_preload_started(&mut self, ctx: &egui::Context) {
        if self.preload_started || self.downloads_paused {
            return;
        }

        let stop_signal = super::backend::replace_stop_signal(&mut self.stop_signal);
        let Ok(activity) = crate::install_activity::register(stop_signal.clone()) else {
            self.downloads_paused = true;
            return;
        };
        self.preload_started = true;
        self.status_message = None;
        for collection in &mut self.collections {
            collection.status = CollectionStatus::Queued;
            collection.files.clear();
        }
        self.release_previews();

        let (tx, rx) = mpsc::channel();
        self.event_rx = Some(rx);
        let cache_root = self.cache_root.clone();
        let repaint = ctx.clone();
        crate::bg_thread::spawn(move || {
            let _activity = activity;
            run_preload_worker(
                &cache_root,
                &|event| {
                    if tx.send(event).is_ok() {
                        repaint.request_repaint_after(Duration::from_millis(50));
                    }
                },
                stop_signal,
            );
            drop(tx);
            repaint.request_repaint();
        });
    }

    pub(super) fn restart_preload(&mut self, ctx: &egui::Context) {
        self.downloads_paused = false;
        self.preload_started = false;
        self.event_rx = None;
        self.status_message = None;
        self.ensure_preload_started(ctx);
    }

    pub(super) fn poll_worker_events(&mut self) {
        let Some(rx) = self.event_rx.take() else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok(event) => {
                    self.disk_sync.note(&event);
                    self.apply_event(event);
                }
                Err(TryRecvError::Empty) => {
                    self.event_rx = Some(rx);
                    break;
                }
                Err(TryRecvError::Disconnected) => {
                    if self.downloads_paused {
                        self.preload_started = false;
                    }
                    break;
                }
            }
        }
    }

    fn apply_event(&mut self, event: GalleryEvent) {
        match event {
            GalleryEvent::Progress {
                id,
                downloaded,
                total,
            } => {
                if let Some(collection) = self.collection_mut(id) {
                    collection.status = CollectionStatus::Downloading { downloaded, total };
                }
            }
            GalleryEvent::FileReady {
                id,
                file_name,
                path,
            } => {
                if let Some(collection) = self.collection_mut(id) {
                    collection.files.insert(file_name, path);
                }
            }
            GalleryEvent::Ready { id, files } => {
                if let Some(collection) = self.collection_mut(id) {
                    let should_keep_applied =
                        matches!(collection.status, CollectionStatus::Applied);
                    collection.files = files;
                    if !should_keep_applied {
                        if is_complete_files(&collection.files) {
                            collection.status = CollectionStatus::Ready;
                        } else {
                            collection.status = CollectionStatus::Paused {
                                downloaded: collection.files.len(),
                                total: expected_file_count(),
                            };
                        }
                    }
                }
            }
            GalleryEvent::Error { id, message } => {
                if let Some(collection) = self.collection_mut(id) {
                    collection.status = CollectionStatus::Error(message);
                }
            }
            GalleryEvent::Paused => {
                self.downloads_paused = true;
                self.preload_started = false;
                for collection in &mut self.collections {
                    if matches!(
                        collection.status,
                        CollectionStatus::Queued | CollectionStatus::Downloading { .. }
                    ) {
                        collection.status = CollectionStatus::Paused {
                            downloaded: collection.files.len(),
                            total: expected_file_count(),
                        };
                    }
                }
            }
        }
    }

    fn collection_mut(&mut self, id: &str) -> Option<&mut CollectionState> {
        self.collections
            .iter_mut()
            .find(|entry| entry.spec.id == id)
    }

    pub(super) fn apply_collection(&mut self, id: &str) {
        let Some(collection_idx) = self.collections.iter().position(|c| c.spec.id == id) else {
            return;
        };

        let status = self.collections[collection_idx].status.clone();
        if !matches!(status, CollectionStatus::Ready | CollectionStatus::Applied) {
            return;
        }

        self.collections[collection_idx].status = CollectionStatus::Applying;
        let collection = &self.collections[collection_idx];
        let request = ApplyRequest {
            target: ApplyTarget::Pack {
                spec: collection.spec,
                files: collection.files.clone(),
                chosen: true,
            },
            size: self.pointer_size,
            live_preview_only: false,
        };
        self.submit_apply(request);
    }
}

/// Builds the initial per-collection state from the static collection specs.
pub(super) fn initial_collection_states() -> Vec<CollectionState> {
    collection_specs()
        .iter()
        .copied()
        .map(|spec| CollectionState {
            spec,
            status: CollectionStatus::Queued,
            files: HashMap::new(),
        })
        .collect()
}
