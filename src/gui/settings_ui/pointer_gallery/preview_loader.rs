//! Request a small batch from the visible rows. Nothing runs before the
//! gallery opens or after its last batch completes.
use super::gallery_task::GalleryTask;
use super::preview::{PreviewTexture, decode_preview_frames};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

// Bound both the decode backlog and texture uploads per UI pass. Even if all
// eight cursors are animated, the decoded pixels occupy at most 1.27 MiB.
const BATCH_SIZE: usize = 8;
type Decoded = Vec<(PathBuf, Vec<egui::ColorImage>)>;

#[derive(Default)]
pub(super) struct PreviewLoader {
    pending: Vec<PathBuf>,
    active: Option<GalleryTask<Decoded>>,
}

impl PreviewLoader {
    pub(super) fn request(&mut self, path: &Path) {
        if self.active.is_none()
            && self.pending.len() < BATCH_SIZE
            && !self.pending.iter().any(|p| p == path)
        {
            self.pending.push(path.to_owned());
        }
    }

    pub(super) fn cancel(&mut self) {
        self.pending.clear();
        self.active = None;
    }

    pub(super) fn submit(&mut self, ctx: &egui::Context) {
        if self.pending.is_empty() {
            return;
        }
        let paths = std::mem::take(&mut self.pending);
        self.active = GalleryTask::start(ctx, "pointer-previews", move |task| {
            let mut decoded = Vec::with_capacity(paths.len());
            for path in paths {
                if task.should_stop() {
                    return None;
                }
                let _usage = super::PACK_USE.read();
                let pixels = decode_preview_frames(&path);
                decoded.push((path, pixels));
            }
            Some(decoded)
        });
    }

    pub(super) fn drain(
        &mut self,
        ctx: &egui::Context,
        texture_cache: &mut HashMap<PathBuf, PreviewTexture>,
        failed: &mut HashSet<PathBuf>,
        now: f64,
    ) {
        let Some(decoded) = GalleryTask::take(&mut self.active) else {
            return;
        };
        for (path, images) in decoded {
            if images.is_empty() {
                failed.insert(path);
                continue;
            }
            let frames: Vec<_> = images
                .into_iter()
                .enumerate()
                .map(|(idx, image)| {
                    ctx.load_texture(
                        format!("pointer_preview_{}_{idx}", path.display()),
                        image,
                        egui::TextureOptions::LINEAR,
                    )
                })
                .collect();
            texture_cache.insert(
                path,
                PreviewTexture {
                    animated: frames.len() > 1,
                    frames,
                    ani_step: 0,
                    last_update_secs: now,
                },
            );
        }
    }
}

#[cfg(test)]
mod preview_batch_tests {
    use super::*;

    #[test]
    fn scrolling_a_catalog_before_drain_keeps_at_most_a_row_in_flight() {
        let root = crate::paths::TestTempDir::new("preview-batch");
        let mut loader = PreviewLoader::default();
        let names = super::super::backend::required_file_names();
        for pack in super::super::backend::collection_specs() {
            let directory = pack.local_dir(root.path());
            for name in names {
                let path = directory.join(name);
                loader.request(&path);
                loader.request(&path);
            }
        }
        let count = loader.pending.len();
        assert_eq!(count, BATCH_SIZE.min(names.len()));
        assert_eq!(loader.pending.iter().collect::<HashSet<_>>().len(), count);
        loader.cancel();
        assert!(loader.pending.is_empty());
    }

    #[test]
    fn closing_and_reopening_releases_uploaded_previews() {
        let ctx = egui::Context::default();
        let mut gallery = super::super::PointerGallery::new();
        let text = crate::gui::locale::LocaleText::get("en");
        for round in 0..3 {
            let path = PathBuf::from(format!("pack_{round}.cur"));
            let image = egui::ColorImage::filled([72, 72], egui::Color32::WHITE);
            gallery.preview_loader.active =
                GalleryTask::start(&ctx, "preview-cycle-test", move |_| {
                    Some(vec![(path, vec![image])])
                });
            let start = std::time::Instant::now();
            while gallery.preview_loader.active.is_some() {
                gallery.preview_loader.drain(
                    &ctx,
                    &mut gallery.preview_textures,
                    &mut gallery.failed_previews,
                    0.0,
                );
                assert!(start.elapsed() < std::time::Duration::from_secs(10));
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert_eq!(gallery.preview_textures.len(), 1);
            let id = gallery.preview_textures.values().next().unwrap().frames[0].id();
            assert!(ctx.tex_manager().read().meta(id).is_some());
            gallery.show_window = false;
            gallery.render(&ctx, &text);
            assert!(gallery.preview_textures.is_empty());
            assert!(ctx.tex_manager().read().meta(id).is_none());
        }
    }

    #[test]
    fn closing_or_invalidating_discards_even_completed_results() {
        let mut loader = PreviewLoader::default();
        let ctx = egui::Context::default();
        let (tx, rx) = std::sync::mpsc::channel();
        loader.active = GalleryTask::start(&ctx, "preview-cancel-test", move |_| {
            tx.send(()).unwrap();
            Some(vec![(PathBuf::from("removed.cur"), Vec::new())])
        });
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        loader.cancel();
        let mut failed = HashSet::new();
        loader.drain(
            &egui::Context::default(),
            &mut HashMap::new(),
            &mut failed,
            0.0,
        );
        assert!(failed.is_empty());
        assert!(loader.active.is_none());
    }
}
