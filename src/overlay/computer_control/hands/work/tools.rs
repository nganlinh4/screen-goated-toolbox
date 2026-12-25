//! Answering a request with any tool, and the picture that belongs to it.

use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use serde_json::{Value, json};

use super::super::program::{Bench, Made};
use super::super::{Job, Picture as Shot, Shown, Trouble, Work, answer};
use super::super::{look, open, playback, system};
use super::{Outcome, Worker};
use crate::overlay::computer_control::eyes::{Eyes, Patience, Screen, View, wait_for_rest};
use crate::overlay::computer_control::trace;
use crate::win_raii::lock_unpoisoned;

/// What came of a request.
struct Served {
    body: Value,
    picture: Picture,
    /// Where the last pointer action landed.
    pointer_mark: Option<(i32, i32)>,
    pictures: Vec<Shot>,
}

enum Picture {
    None,
    /// Only a part of a screen, which does not count as the last one shown.
    Part(Box<View>),
    Now(Option<Screen>),
    /// The screen in use, once it is at rest.
    AtRest(Patience),
}

impl Picture {
    fn after(has_changed: bool, patience: Patience) -> Self {
        if has_changed {
            Self::AtRest(patience)
        } else {
            Self::None
        }
    }
}

impl Served {
    fn new(body: Value, picture: Picture) -> Self {
        Self {
            body,
            picture,
            pointer_mark: None,
            pictures: Vec::new(),
        }
    }

    fn made(made: Made) -> Self {
        Self {
            pictures: made.pictures,
            ..Self::new(made.body, Picture::AtRest(Patience::PICTURE))
        }
    }

    fn acted(outcome: Outcome) -> Self {
        Self {
            body: outcome.body,
            picture: Picture::Now(None),
            pointer_mark: outcome.pointer_mark,
            pictures: outcome.motion_frames,
        }
    }
}

impl Worker {
    /// Returns whether later requests may still run.
    pub(super) fn serve(
        &self,
        eyes: Result<&Eyes, &anyhow::Error>,
        bench: &mut Bench,
        job: Job,
        open_jobs: &AtomicUsize,
    ) -> bool {
        #[cfg(test)]
        if let Err(held) = crate::overlay::computer_control::hands::fence::check_work(&job.work) {
            let trouble = Trouble::Problem("fenced", held.to_string());
            let body = answer(0, 0, &[], Some(&trouble));
            self.report(job, body, None, Vec::new(), open_jobs);
            return true;
        }
        if let Work::Playback(request) = &job.work {
            let body = playback::execute(request, &self.reins);
            let is_done = body["status"] == "done";
            self.report(job, body, None, Vec::new(), open_jobs);
            return is_done;
        }
        let eyes = match eyes {
            Ok(eyes) => eyes,
            Err(error) => {
                trace::event!("event=batch_failed reason=screen_unavailable");
                let trouble = Trouble::Problem(
                    "screen_unavailable",
                    format!("cannot see the screen: {error:#}"),
                );
                let body = answer(0, 0, &[], Some(&trouble));
                self.report(job, body, None, Vec::new(), open_jobs);
                return true;
            }
        };
        let started = Instant::now();
        let mut served = self.serve_seen(eyes, bench, &job.work);
        let acted = started.elapsed();
        if let Picture::AtRest(patience) = served.picture {
            served.picture = Picture::Now(None);
            if let Ok(screen) = Screen::in_use() {
                // A stop is noticed right below.
                let _ = wait_for_rest(screen, patience, &self.reins);
            }
        }
        let mut view = None;
        if let Err(why) = self.reins.check() {
            served.body["status"] = "stopped".into();
            served.body["because"] = why.reason().into();
        } else {
            view = match served.picture {
                Picture::Part(view) => Some(*view),
                Picture::Now(screen) => self.fresh_view(eyes, screen, served.pointer_mark),
                Picture::None | Picture::AtRest(_) => None,
            };
        }
        if !served.pictures.is_empty() {
            served.body["pictures"] = served.pictures.len().into();
        }
        crate::log_info!(
            "[Control] {} {} acted_ms={} total_ms={}",
            job.tool,
            trace::status(&served.body),
            acted.as_millis(),
            started.elapsed().as_millis()
        );
        let is_done = served.body["status"] == "done";
        self.report(job, served.body, view, served.pictures, open_jobs);
        is_done
    }

    fn serve_seen(&self, eyes: &Eyes, bench: &mut Bench, work: &Work) -> Served {
        match work {
            Work::Steps(plan) => Served::acted(self.carry_out(eyes, plan)),
            Work::Batch(batch) => Served::acted(self.carry_out_batch(eyes, batch)),
            Work::Look(request) => self.look(eyes, request),
            Work::Read(passage) => Served::new(
                match self.reins.check() {
                    Ok(()) => eyes.read_page(passage),
                    Err(why) => answer(0, 1, &[], Some(&Trouble::Stopped(why))),
                },
                Picture::None,
            ),
            Work::Program(request) => Served::made(bench.run(request, Some(eyes), &self.reins)),
            Work::Native(calls) => Served::made(bench.carry_out(calls, Some(eyes), &self.reins)),
            Work::OpenUrl(url) => {
                let body = open::execute_url(url, &self.reins);
                let is_done = body["status"] == "done";
                Served::new(body, Picture::after(is_done, Patience::OPENED))
            }
            Work::System(request) => {
                let (body, is_visual) = system::execute(request, &self.judge, bench, &self.reins);
                let shows = is_visual && body["status"] == "done";
                Served::new(body, Picture::after(shows, Patience::OPENED))
            }
            Work::Playback(_) => unreachable!("served without the screen"),
        }
    }

    fn look(&self, eyes: &Eyes, request: &look::Request) -> Served {
        let wanted = request.screen.and_then(|number| {
            Screen::all()
                .into_iter()
                .find(|screen| screen.number == number)
        });
        let Some(region) = request.region else {
            return Served::new(json!({ "status": "done" }), Picture::Now(wanted));
        };
        let shown = lock_unpoisoned(&self.shown).clone();
        let part = wanted
            .map_or_else(Screen::in_use, Ok)
            .and_then(|screen| look::zoom_view(eyes, screen, region, shown.as_ref()));
        match part {
            Ok(view) => Served::new(
                json!({ "status": "done", "zoomed": true }),
                Picture::Part(Box::new(view)),
            ),
            Err(error) => Served::new(
                json!({ "status": "problem", "problem": error.to_string() }),
                Picture::None,
            ),
        }
    }

    fn fresh_view(
        &self,
        eyes: &Eyes,
        wanted: Option<Screen>,
        pointer_mark: Option<(i32, i32)>,
    ) -> Option<View> {
        let screen = wanted.map_or_else(Screen::in_use, Ok);
        match screen.and_then(|screen| eyes.look_marked(screen, pointer_mark)) {
            Ok(view) => {
                let mut shown = lock_unpoisoned(&self.shown);
                if self.reins.is_stopped() {
                    return None;
                }
                *shown = Some(Shown::from(&view));
                Some(view)
            }
            Err(error) => {
                crate::log_info!("[Control] no picture: {error:#}");
                None
            }
        }
    }
}
