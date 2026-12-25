//! Looks at the screen on its own thread, so listening never waits for it.

use std::sync::mpsc::{Receiver, Sender, channel};

use crate::overlay::computer_control::eyes::{Eyes, Screen, View};
use crate::overlay::computer_control::trace;

pub(super) struct Lookout {
    wishes: Sender<()>,
    views: Receiver<Option<View>>,
    looking: bool,
}

impl Lookout {
    pub(super) fn new() -> Self {
        let (wishes, asked) = channel::<()>();
        let (sender, views) = channel();
        trace::spawn(move || {
            let eyes = Eyes::new();
            while asked.recv().is_ok() {
                let view = eyes
                    .as_ref()
                    .ok()
                    .and_then(|eyes| eyes.look(Screen::in_use().ok()?).ok());
                if sender.send(view).is_err() {
                    return;
                }
            }
        });
        Self {
            wishes,
            views,
            looking: false,
        }
    }

    /// Ask for a look, unless one is on its way.
    pub(super) fn look(&mut self) {
        if !self.looking {
            self.looking = self.wishes.send(()).is_ok();
        }
    }

    /// The finished look: `Some(None)` when the screen could not be read.
    pub(super) fn seen(&mut self) -> Option<Option<View>> {
        let view = self.views.try_recv().ok()?;
        self.looking = false;
        Some(view)
    }
}
