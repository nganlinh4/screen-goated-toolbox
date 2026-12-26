//! Looks at the screen on its own thread, so listening never waits for it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::host::HostEyes;
use crate::trace;
use crate::types::View;

pub(crate) struct Lookout {
    wishes: Sender<()>,
    views: Receiver<Option<View>>,
    looking: bool,
}

impl Lookout {
    pub(crate) fn new(eyes: Arc<dyn HostEyes>) -> Self {
        let (wishes, asked) = channel::<()>();
        let (sender, views) = channel();
        trace::spawn(move || {
            while asked.recv().is_ok() {
                let view = eyes
                    .active_screen()
                    .and_then(|screen| {
                        let pointer = eyes.cursor_pos();
                        eyes.look(screen, pointer)
                    })
                    .ok();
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
    pub(crate) fn look(&mut self) {
        if !self.looking {
            self.looking = self.wishes.send(()).is_ok();
        }
    }

    /// The finished look: `Some(None)` when the screen could not be read.
    pub(crate) fn seen(&mut self) -> Option<Option<View>> {
        let view = self.views.try_recv().ok()?;
        self.looking = false;
        Some(view)
    }
}
