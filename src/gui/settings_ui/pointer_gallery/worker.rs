use super::GalleryEvent;
use super::backend::{collection_specs, preload_collection};
use std::sync::atomic::Ordering;

pub(super) fn run_preload_worker(
    cache_root: &std::path::Path,
    tx: &dyn Fn(GalleryEvent),
    stop_signal: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    for spec in collection_specs().iter().copied() {
        if stop_signal.load(Ordering::Relaxed) {
            tx(GalleryEvent::Paused);
            break;
        }

        match preload_collection(spec, cache_root, tx, stop_signal.as_ref()) {
            Ok(files) => {
                tx(GalleryEvent::Ready { id: spec.id, files });
            }
            Err(message) => {
                tx(GalleryEvent::Error {
                    id: spec.id,
                    message,
                });
            }
        }

        if stop_signal.load(Ordering::Relaxed) {
            tx(GalleryEvent::Paused);
            break;
        }
    }
}
