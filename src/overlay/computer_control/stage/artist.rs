//! Draws on its own thread, so the voice and the hands never wait for a
//! drawing, and keeps drawings attached to what they are about.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};

use sgt_control_core::stage_shared::{
    Entry, Frame, Request, calm_map_from_glance, moment_after, reported, without_doubles,
};
use sgt_control_core::trace;

use super::windows_place::Placer;
use super::windows_ties::{About, HAND, Ties};
use super::{board, painter};
use crate::overlay::computer_control::eyes::{
    Area, Eyes, screen_all, screen_glance, screen_in_use,
};
use crate::overlay::computer_control::{orb, session};
use crate::win_raii::lock_unpoisoned;

/// How often drawings look where their target went.
const FOLLOW_EVERY: Duration = Duration::from_millis(80);
/// All items of one request are looked for in this time.
const SEARCH_WITHIN: Duration = Duration::from_millis(3500);

pub(super) enum Order {
    Show(Request, Option<Reply>),
    Mark(Area, f64),
    Clear,
    ClearMarks,
}

/// Where the report goes, and who decides whether there is a drawing.
pub(super) struct Reply {
    pub sender: SyncSender<Value>,
    pub claim: Claim,
}

/// Either the artist draws or the caller stops waiting: whoever takes the claim
/// first decides, so no drawing appears after it was reported as failed.
#[derive(Clone, Default)]
pub(super) struct Claim(Arc<AtomicBool>);

impl Claim {
    pub(super) fn take(&self) -> bool {
        !self.0.swap(true, Ordering::SeqCst)
    }
}

/// An order with the turn it belongs to.
type Dated = (Option<trace::Context>, Order);

/// Hand an order to the artist, starting it on the first one.
pub(super) fn order(order: Order) {
    static QUEUE: LazyLock<Mutex<Option<Sender<Dated>>>> = LazyLock::new(Mutex::default);
    let order = (trace::here(), order);
    let mut queue = lock_unpoisoned(&QUEUE);
    let refused = match queue.as_ref() {
        Some(sender) => sender.send(order).err().map(|unsent| unsent.0),
        None => Some(order),
    };
    if let Some(order) = refused {
        let (sender, orders) = channel();
        let _ = sender.send(order);
        *queue = Some(sender);
        std::thread::spawn(move || match Eyes::new() {
            Ok(eyes) => Artist::new(eyes).work(&orders),
            Err(error) => crate::log_info!("[Control] cannot draw: {error:#}"),
        });
    }
}

struct Artist {
    eyes: Eyes,
    ties: Ties,
}

impl Artist {
    fn new(eyes: Eyes) -> Self {
        Self {
            eyes,
            ties: Ties::default(),
        }
    }

    fn work(mut self, orders: &Receiver<Dated>) {
        loop {
            let order = if self.ties.is_empty() {
                orders.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                orders.recv_timeout(FOLLOW_EVERY)
            };
            match order {
                Ok((turn, order)) => {
                    trace::enter(turn);
                    self.carry_out(order);
                }
                Err(RecvTimeoutError::Timeout) => self.follow(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn carry_out(&mut self, order: Order) {
        match order {
            Order::Show(request, reply) => {
                let claim = reply.as_ref().map(|reply| &reply.claim);
                let report = self.show(request, claim).unwrap_or_else(|error| {
                    crate::log_info!("[Control] drawing failed: {error:#}");
                    json!({ "status": "problem", "problem": error.to_string() })
                });
                if let Some(reply) = reply {
                    let _ = reply.sender.send(report);
                }
            }
            Order::Mark(area, seconds) => {
                if let Err(error) = self.mark(area, seconds) {
                    crate::log_info!("[Control] drawing failed: {error:#}");
                }
            }
            // The board was cleared already, but a drawing that was still being
            // placed may have come after that.
            Order::Clear => {
                board::clear();
                self.ties.remove("*");
                painter::put_away("*");
            }
            Order::ClearMarks => {
                board::clear_marks();
                self.ties.remove_marks();
                painter::put_away("*");
            }
        }
    }

    fn show(&mut self, request: Request, claim: Option<&Claim>) -> Result<Value> {
        let screen = session::shown_screen().map_or_else(screen_in_use, Ok)?;
        let placer = Placer {
            eyes: &self.eyes,
            screen,
            until: Instant::now() + SEARCH_WITHIN,
        };
        let places = request
            .items
            .iter()
            .map(|item| placer.place(item))
            .collect();
        let places = without_doubles(&request.items, places);
        if claim.is_some_and(|claim| !claim.take()) {
            sgt_control_core::trace_event!("event=drawing_withdrawn items={}", places.len());
            return Ok(Value::Null);
        }

        for id in &request.clear {
            painter::put_away(id);
            self.ties.remove(id);
        }
        let now = Instant::now();
        let (scale, origin) = orb::page_frame();
        let frame = Frame::new(scale, origin);
        let screen_in_page = frame.rect(screen.area);
        let (mut entries, mut sketches) = (Vec::new(), Vec::new());
        let (mut bounds_of, mut missing) = (Vec::new(), Vec::new());
        for (item, place) in request.items.into_iter().zip(places) {
            let placed = match place {
                Ok(placed) => placed,
                Err(why) => {
                    missing.push(format!("{}: {why}", item.id));
                    continue;
                }
            };
            let (bounds, point) = reported(&item, &placed, screen);
            if let Some([left, top, right, bottom]) = bounds {
                bounds_of.push(json!({
                    "id": item.id, "left": left, "top": top, "right": right, "bottom": bottom,
                }));
            } else if let Some([x, y]) = point {
                bounds_of.push(json!({ "id": item.id, "x": x, "y": y }));
            }
            let mut spec = placed.look;
            frame.convert(&mut spec, placed.area);
            let expires = moment_after(now, spec["stay"].as_f64());
            match placed.area {
                Some(area) => {
                    let about = About {
                        area,
                        name: placed.name,
                        screen,
                        until: expires,
                    };
                    self.ties.add(&self.eyes, &item.id, about);
                }
                None => self.ties.remove(&item.id),
            }
            if let Some(idea) = item.idea {
                let side = |name: &str| spec[name].as_f64().unwrap_or_default();
                sketches.push(painter::Order {
                    id: item.id.clone(),
                    idea,
                    size: (side("width"), side("height")),
                });
            }
            let text = spec["text"].as_str().filter(|text| !text.is_empty());
            entries.push(Entry {
                text: text.map(str::to_string),
                id: item.id,
                kind: item.kind.to_string(),
                bounds,
                point,
                expires,
                rings: moment_after(now, spec["seconds"].as_f64()),
                spec,
                screen: screen_in_page.clone(),
                moved: None,
                picture: None,
            });
        }
        let report = report(entries.len(), bounds_of, missing);
        let map = trace::timed("calm_map", || screen_glance(screen))
            .map(|glance| calm_map_from_glance(screen, &frame, &glance))
            .inspect_err(|error| crate::log_info!("[Control] no calm map: {error:#}"))
            .ok();
        board::show(entries, &request.clear, &screen_in_page, map);
        sketches.into_iter().for_each(painter::paint);
        Ok(report)
    }

    fn mark(&mut self, area: Area, seconds: f64) -> Result<()> {
        let screen = match screen_all()
            .into_iter()
            .find(|screen| screen.area.contains(area.center()))
        {
            Some(screen) => screen,
            None => screen_in_use()?,
        };
        let about = About {
            area,
            name: None,
            screen,
            until: moment_after(Instant::now(), Some(seconds)),
        };
        self.ties.add(&self.eyes, HAND, about);
        let (scale, origin) = orb::page_frame();
        let frame = Frame::new(scale, origin);
        let mut look = json!({
            "id": HAND, "kind": "ring", "stay": seconds, "size": "small", "quick": true
        });
        frame.convert(&mut look, Some(area));
        board::flash(look, &frame.rect(screen.area));
        Ok(())
    }

    /// Tell the page which drawings have to move, hide, or come back, and
    /// remove those whose place is gone.
    fn follow(&mut self) {
        let mut missed = Vec::new();
        for lost in self.ties.follow(&self.eyes) {
            painter::put_away(&lost.id);
            board::remove(&lost.id);
            if lost.was_to_stay {
                missed.push(lost.id);
            }
        }
        if !missed.is_empty() {
            session::tell(&format!(
                "What these drawings were about is no longer on the screen, so they were \
                 removed: {}. Mention it only if it matters to the user.",
                missed.join(", ")
            ));
        }
    }
}

/// What the model learns about its drawings.
fn report(drawn: usize, placed: Vec<Value>, missing: Vec<String>) -> Value {
    // Not a single item could be drawn.
    let has_failed = drawn == 0 && !missing.is_empty();
    let mut report = json!({ "status": if has_failed { "problem" } else { "done" } });
    if !placed.is_empty() {
        report["placed"] = placed.into();
    }
    if !missing.is_empty() {
        report["missing"] = missing.into();
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_without_a_drawing_is_no_success() {
        let missing = || vec!["a: nothing called \"Save\" on screen now".to_string()];
        assert_eq!(report(0, Vec::new(), missing())["status"], "problem");
        let some = report(1, Vec::new(), missing());
        assert_eq!(some["status"], "done");
        assert_eq!(some["missing"].as_array().map(Vec::len), Some(1));
        // Only clearing.
        assert_eq!(report(0, Vec::new(), Vec::new())["status"], "done");
    }

    #[test]
    fn only_one_side_decides_about_a_drawing() {
        let (caller, artist) = (Claim::default(), Claim::default());
        assert!(caller.take());
        assert!(!caller.clone().take());
        assert!(artist.take());
    }
}
