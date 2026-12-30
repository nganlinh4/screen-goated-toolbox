//! One cancellable worker per kind of visible gallery work.
use crate::task_runtime::{self, TaskClass, TaskContext, TaskTicket};
use eframe::egui;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub(super) struct GalleryTask<T> {
    output: Arc<OnceLock<T>>,
    ticket: TaskTicket,
}

impl<T: Send + Sync + 'static> GalleryTask<T> {
    pub(super) fn start(
        ctx: &egui::Context,
        name: &'static str,
        work: impl FnOnce(TaskContext) -> Option<T> + Send + 'static,
    ) -> Option<Self> {
        let output = Arc::new(OnceLock::new());
        let writer = output.clone();
        let repaint = ctx.clone();
        let ticket = task_runtime::spawn(TaskClass::Io, name, move |task| {
            if let Some(value) = work(task) {
                let _ = writer.set(value);
                // Release the sole worker reference before waking the UI.
                drop(writer);
                repaint.request_repaint();
            }
        });
        match ticket {
            Ok(ticket) => Some(Self { output, ticket }),
            Err(_) => {
                ctx.request_repaint_after(Duration::from_millis(150));
                None
            }
        }
    }

    pub(super) fn take(slot: &mut Option<Self>) -> Option<T> {
        // A running worker still owns its reference. If it exited without
        // publishing, clear the slot too so the next frame can retry.
        let value = Arc::get_mut(&mut slot.as_mut()?.output)?.take();
        *slot = None;
        value
    }
}

impl<T> Drop for GalleryTask<T> {
    fn drop(&mut self) {
        self.ticket.cancel();
    }
}
