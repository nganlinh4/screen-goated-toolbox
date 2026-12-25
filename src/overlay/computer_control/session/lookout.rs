//! Looks at the screen on its own thread, so listening never waits for it.

use std::sync::mpsc::{Receiver, Sender, channel};

use super::errand::Errand;
use crate::overlay::computer_control::eyes::{Eyes, Screen, View, changed};
use crate::overlay::computer_control::hands::Shown;
use crate::overlay::computer_control::trace;

pub(super) struct Lookout {
    wishes: Sender<()>,
    views: Receiver<Option<View>>,
    looking: bool,
    video: Errand<Option<(Shown, Vec<u8>)>>,
    previous: Option<Shown>,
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
            video: Errand::new(),
            previous: None,
        }
    }

    /// Ask for a look, unless one is on its way.
    pub(super) fn look(&mut self) {
        if !self.looking {
            self.looking = self.wishes.send(()).is_ok();
        }
    }

    pub(super) fn is_looking(&self) -> bool {
        self.looking
    }

    /// The finished look: `Some(None)` when the screen could not be read.
    pub(super) fn seen(&mut self) -> Option<Option<View>> {
        let view = self.views.try_recv().ok()?;
        self.looking = false;
        Some(view)
    }

    /// A tiny comparison precedes encoding. Keep the worker's targeting
    /// reference independent of these background frames.
    pub(super) fn observe(&mut self) {
        if self.video.is_pending() || self.looking {
            return;
        }
        let previous = self.previous.clone();
        self.video.start(move || {
            let screen = Screen::in_use().ok()?;
            let glance = screen.glance().ok()?;
            if previous.is_some_and(|last| last.screen == screen && !changed(&last.glance, &glance))
            {
                return None;
            }
            Some((
                Shown {
                    screen,
                    glance,
                    front_hwnd: None,
                    front_title: None,
                    controls: Vec::new(),
                    cursor: None,
                },
                screen.picture().ok()?,
            ))
        });
    }

    pub(super) fn frame(&mut self) -> Option<Vec<u8>> {
        let (shown, picture) = self.video.next()??;
        self.previous = Some(shown);
        Some(picture)
    }

    /// Seed the video baseline from the latest view already delivered to Live,
    /// so unchanged screens never send duplicate frames when a batch starts.
    pub(super) fn seed_video(&mut self, shown: Option<Shown>) {
        if self.previous.is_none() {
            self.previous = shown;
        }
    }

    pub(super) fn stop_video(&mut self) {
        if self.video.is_pending() {
            self.video.forget();
        }
        self.previous = None;
    }
}
