//! Windows `HostHands` adapter wrapping the single-threaded desktop worker queue.

use std::sync::{Arc, Mutex};

use sgt_control_core::host::HostHands;
use sgt_control_core::judge::Judge;
use sgt_control_core::types::{Job, Report, Stopped, View};

use crate::overlay::computer_control::hands::{Hands, LastShown, Shown, batch_progress};
use crate::win_raii::lock_unpoisoned;

pub(super) struct WindowsHostHands {
    inner: Mutex<Hands>,
    shown: LastShown,
}

impl WindowsHostHands {
    pub(super) fn new(judge: Judge, shown: LastShown) -> Self {
        Self {
            inner: Mutex::new(Hands::new(judge, Arc::clone(&shown))),
            shown,
        }
    }
}

impl HostHands for WindowsHostHands {
    fn submit(&self, job: Job) {
        lock_unpoisoned(&self.inner).submit(job);
    }

    fn next_report(&self) -> Option<Report> {
        lock_unpoisoned(&self.inner).next_report()
    }

    fn is_busy(&self) -> bool {
        lock_unpoisoned(&self.inner).is_busy()
    }

    fn stop(&self, why: Stopped) {
        lock_unpoisoned(&self.inner).stop(why);
    }

    fn retire(&self, why: Stopped) {
        lock_unpoisoned(&self.inner).retire(why);
    }

    fn begin_task(&self) {
        lock_unpoisoned(&self.inner).reins().begin_task();
    }

    fn taken_over(&self) -> Option<Stopped> {
        lock_unpoisoned(&self.inner).reins().taken_over()
    }

    fn hold(&self, held: bool) {
        lock_unpoisoned(&self.inner).reins().hold(held);
    }

    fn batch_progress(&self) -> Option<String> {
        batch_progress()
    }

    fn note_shown(&self, view: Option<&View>) {
        *lock_unpoisoned(&self.shown) = view.map(Shown::from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::host::transport::WindowsHostTransport;
    use sgt_control_core::types::{Area, ControlSummary, Screen, Snapshot};

    #[test]
    fn note_shown_updates_and_clears_the_shared_last_shown_view() {
        let shown = LastShown::default();
        let judge = Judge::new(String::new(), Arc::new(WindowsHostTransport));
        let hands = WindowsHostHands::new(judge, Arc::clone(&shown));
        let view = View {
            screen: Screen {
                area: Area {
                    left: 0,
                    top: 0,
                    width: 1920,
                    height: 1080,
                },
                number: 2,
                count: 2,
            },
            front_id: 42,
            front_title: "Target Window".to_string(),
            jpeg: vec![1, 2, 3],
            notes: String::new(),
            glance: vec![7, 8, 9],
            snapshot: Snapshot {
                controls: vec![ControlSummary {
                    id: 5,
                    kind: "button".to_string(),
                    name: "Save".to_string(),
                    ..ControlSummary::default()
                }],
                ..Snapshot::default()
            },
        };

        hands.note_shown(Some(&view));
        let saved = lock_unpoisoned(&shown).clone().expect("shown populated");
        assert_eq!(saved.screen, view.screen);
        assert_eq!(saved.front_hwnd, Some(42));
        assert_eq!(saved.front_title.as_deref(), Some("Target Window"));
        assert_eq!(saved.glance, vec![7, 8, 9]);
        assert_eq!(saved.controls.len(), 1);
        assert_eq!(saved.controls[0].id, 5);

        hands.note_shown(None);
        assert!(lock_unpoisoned(&shown).is_none());
    }
}
