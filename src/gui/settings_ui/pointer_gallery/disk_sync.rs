//! Only the open gallery observes changes made outside its own download worker.
use super::backend::{self, collection_specs, expected_file_count, is_collection_downloading};
use super::gallery_task::GalleryTask;
use super::{CollectionStatus, GalleryEvent, PointerGallery};
use eframe::egui;
use std::collections::HashSet;
use std::time::Duration;

type Snapshot = Vec<Vec<&'static str>>;

#[derive(Default)]
pub(super) struct DiskSync {
    active: Option<GalleryTask<Snapshot>>,
    started: Option<f64>,
    changed: HashSet<&'static str>,
}

impl DiskSync {
    pub(super) fn reset(&mut self) {
        self.active = None;
        self.started = None;
        self.changed.clear();
    }

    pub(super) fn note(&mut self, event: &GalleryEvent) {
        if self.active.is_none() {
            return;
        }
        match event {
            GalleryEvent::FileReady { id, .. }
            | GalleryEvent::Ready { id, .. }
            | GalleryEvent::Progress { id, .. }
            | GalleryEvent::Error { id, .. } => {
                self.changed.insert(id);
            }
            GalleryEvent::Paused => self.reset(),
        }
    }
}

impl PointerGallery {
    pub(super) fn sync_collections_from_disk(&mut self, ctx: &egui::Context) {
        if let Some(snapshot) = GalleryTask::take(&mut self.disk_sync.active) {
            self.apply_snapshot(snapshot);
        }
        if self.disk_sync.active.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let interval = if self.event_rx.is_some() || backend::downloading_collection_count() != 0 {
            1.2
        } else {
            8.0
        };
        if let Some(last) = self.disk_sync.started
            && now - last < interval
        {
            ctx.request_repaint_after(Duration::from_secs_f64(interval - (now - last)));
            return;
        }
        let root = self.cache_root.clone();
        self.disk_sync.changed.clear();
        self.disk_sync.active = GalleryTask::start(ctx, "pointer-packs", move |task| {
            let mut packs = Vec::with_capacity(collection_specs().len());
            for &spec in collection_specs() {
                if task.should_stop() {
                    return None;
                }
                packs.push(backend::installed_roles(&spec.local_dir(&root)));
            }
            Some(packs)
        });
        if self.disk_sync.active.is_some() {
            self.disk_sync.started = Some(now);
        }
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        let total = expected_file_count();
        for (pack, names) in self.collections.iter_mut().zip(snapshot) {
            // A download event that arrived after the scan started is newer.
            if self.disk_sync.changed.contains(pack.spec.id) {
                continue;
            }
            if pack.files.len() != names.len()
                || names.iter().any(|name| !pack.files.contains_key(*name))
            {
                let directory = pack.spec.local_dir(&self.cache_root);
                pack.files.retain(|name, path| {
                    if names.contains(&name.as_str()) {
                        return true;
                    }
                    self.preview_loader.cancel();
                    self.preview_textures.remove(path);
                    self.failed_previews.remove(path);
                    false
                });
                for name in names {
                    if !pack.files.contains_key(name) {
                        pack.files.insert(name.to_owned(), directory.join(name));
                    }
                }
            }
            let downloaded = pack.files.len();
            pack.status = match pack.status {
                CollectionStatus::Applying => continue,
                CollectionStatus::Applied if downloaded == total => continue,
                _ if downloaded == total => CollectionStatus::Ready,
                _ if is_collection_downloading(pack.spec.id) => {
                    CollectionStatus::Downloading { downloaded, total }
                }
                CollectionStatus::Error(_) => continue,
                _ if downloaded > 0 || self.downloads_paused => {
                    CollectionStatus::Paused { downloaded, total }
                }
                _ => CollectionStatus::Queued,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_preserve_newer_installs_and_clear_removed_previews() {
        let root = crate::paths::TestTempDir::new("pointer-sync");
        let mut gallery = PointerGallery::new();
        gallery.cache_root = root.path().to_owned();
        let spec = gallery.collections[0].spec;
        let name = backend::required_file_names()[0];
        let path = spec.local_dir(root.path()).join(name);
        gallery.collections[0]
            .files
            .insert(name.to_owned(), path.clone());
        gallery.failed_previews.insert(path.clone());
        gallery.disk_sync.changed.insert(spec.id);
        gallery.apply_snapshot(vec![vec![]]);
        assert!(gallery.collections[0].files.contains_key(name));
        gallery.disk_sync.reset();
        gallery.apply_snapshot(vec![vec![]]);
        assert!(gallery.collections[0].files.is_empty());
        assert!(gallery.failed_previews.is_empty());

        gallery.collections[0].status = CollectionStatus::Error("retry".into());
        gallery.apply_snapshot(vec![vec![name]]);
        assert!(matches!(
            gallery.collections[0].status,
            CollectionStatus::Error(_)
        ));
        gallery.apply_snapshot(vec![backend::required_file_names().to_vec()]);
        assert!(matches!(
            gallery.collections[0].status,
            CollectionStatus::Ready
        ));
        gallery.collections[0].status = CollectionStatus::Applied;
        gallery.apply_snapshot(vec![backend::required_file_names().to_vec()]);
        assert!(matches!(
            gallery.collections[0].status,
            CollectionStatus::Applied
        ));
    }
}
