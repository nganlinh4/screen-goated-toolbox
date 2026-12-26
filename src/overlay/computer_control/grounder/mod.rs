//! Local visual grounder (`Deixis-0.8B` via `llama.cpp` Vulkan+CPU).
//!
//! Supplies fast, pixel-accurate click coordinates (~6 px median error) and
//! tight bounding boxes (~0.81 IoU) for unlabeled icons, `<canvas>` surfaces,
//! disambiguated dialogs, and `show` overlays without cloud latency or quota.
//!
//! It says WHERE a thing is, never WHETHER: asked for something that is not on
//! the screen it still names a place. Whoever acts on an answer has to make
//! sure of it first.
//!
//! Falls back cleanly to `None` whenever no server is ready: the optional
//! component is missing, still loading, or too large for this PC.

mod hardware;
mod keeper;
mod parse;
pub(in crate::overlay::computer_control) mod setup;
mod worker;

use std::cell::OnceCell;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use sgt_control_core::{diary, trace};

use crate::overlay::computer_control::eyes::{Area, Screen, attended, screen_picture_within};
use crate::overlay::computer_control::orb;
use worker::{Unanswered, Worker};

/// The piece of the screen around a rough place, shown pixel by pixel. At least
/// this large, and on larger monitors the same share of them.
const PIECE: (i32, i32) = (768, 540);
/// In thousandths of the screen. An answer farther from the rough place than
/// this is about some other thing. The worst places a model gave were 80 to 90
/// off, and an answer for something hidden can be anywhere.
const NEAR: f64 = 100.0;

/// Have the server ready when a session starts, downloading it first if need
/// be. Until then the session goes on with names and text only.
pub(super) fn warm_up_async() {
    keeper::session_began();
}

/// The orb closed: end a running download or start, and free the memory soon.
pub(super) fn session_ended() {
    keeper::session_ended();
}

/// Stop the running worker, release its component leases, and free VRAM/RAM.
pub(crate) fn shutdown() {
    keeper::stop();
}

/// Whether a question would be answered now.
pub(super) fn is_ready() -> bool {
    keeper::ready().is_some()
}

/// The search for one thing. All its questions share one time limit, and the
/// whole screen is looked over once at most.
pub(super) struct Search<'a> {
    screen: Screen,
    target: &'a str,
    until: OnceCell<Instant>,
    anywhere: OnceCell<Option<(i32, i32)>>,
}

impl<'a> Search<'a> {
    pub(super) fn new(screen: Screen, target: &'a str) -> Self {
        Self {
            screen,
            target: target.trim(),
            until: OnceCell::new(),
            anywhere: OnceCell::new(),
        }
    }

    /// Where near `hint` it is: first in the piece around it, which keeps small
    /// icons sharp and equal controls elsewhere out, then on the whole screen.
    /// `check` is asked while waiting and ends the search when it fails.
    pub(super) fn near<E>(
        &self,
        hint: (i32, i32),
        check: impl Fn() -> Result<(), E>,
    ) -> Result<Option<(i32, i32)>, E> {
        let piece = Screen {
            area: self.screen.piece_around(hint, piece_size(self.screen.area)),
            ..self.screen
        };
        let found = match self.point(piece, &check)? {
            Some(point) => Some(point),
            None => self.anywhere(check)?,
        };
        Ok(found.filter(|&point| is_near(self.screen, point, hint)))
    }

    /// Where on the whole screen it is.
    pub(super) fn anywhere<E>(
        &self,
        check: impl Fn() -> Result<(), E>,
    ) -> Result<Option<(i32, i32)>, E> {
        if let Some(found) = self.anywhere.get() {
            return Ok(*found);
        }
        let found = self.point(self.screen, &check)?;
        Ok(*self.anywhere.get_or_init(|| found))
    }

    fn point<E>(
        &self,
        part: Screen,
        check: &impl Fn() -> Result<(), E>,
    ) -> Result<Option<(i32, i32)>, E> {
        if self.target.is_empty() {
            return Ok(None);
        }
        let prompt = parse::click_prompt(self.target);
        let until = |worker: &Worker| {
            *self
                .until
                .get_or_init(|| Instant::now() + worker.backend().patience())
        };
        let Some(answer) = ask(self.screen, part, prompt, until, check)? else {
            return Ok(None);
        };
        // Its own words may well name the thing, but are never the thing.
        let point = parse::parse_point(&answer.raw, part)
            .filter(|&point| !orb::covered().iter().any(|own| own.contains(point)));
        let place = point.map(|point| self.screen.to_model(point));
        let mode = match part == self.screen {
            true => "point",
            false => "point_crop",
        };
        answer.record(mode, self.target, place.map(|(x, y)| json!([x, y])));
        Ok(point)
    }
}

/// Locate the tight bounding box of `target` on `screen` for `show` overlays.
/// Returns `None` if unavailable, not yet installed, or unparseable.
pub(super) fn locate_box(screen: Screen, target: &str) -> Option<Area> {
    let target = target.trim();
    if target.is_empty() {
        return None;
    }
    let until = |worker: &Worker| Instant::now() + worker.backend().patience();
    let on = || Ok::<(), Infallible>(());
    let Ok(answer) = ask(screen, screen, parse::box_prompt(target), until, &on);
    let answer = answer?;
    let area = parse::parse_box(&answer.raw, screen);
    let corners = area.map(|area| {
        let (left, top) = screen.to_model((area.left, area.top));
        let (right, bottom) = screen.to_model((area.left + area.width, area.top + area.height));
        json!([left, top, right, bottom])
    });
    answer.record("box", target, corners);
    area
}

struct Answer {
    raw: String,
    backend: String,
    elapsed_ms: u128,
}

impl Answer {
    fn record(&self, mode: &str, target: &str, place: Option<Value>) {
        let Self {
            raw,
            backend,
            elapsed_ms,
        } = self;
        sgt_control_core::trace_event!(
            "event=local_grounder mode={mode} ms={elapsed_ms} hit={}",
            place.is_some()
        );
        diary::note("  grounder", || {
            let place = place.as_ref().map_or("nothing".into(), Value::to_string);
            format!("{mode} {target:?} -> {place} ({elapsed_ms}ms)")
        });
        trace::capture_json(
            "local_grounder",
            json!({
                "mode": mode,
                "backend": backend,
                "target": target,
                "elapsed_ms": elapsed_ms,
                "place": place,
                "raw": raw.trim(),
            }),
        );
    }
}

/// Ask about a part of the screen, unless no server is ready or it takes longer
/// than `until` allows.
fn ask<E>(
    screen: Screen,
    part: Screen,
    prompt: String,
    until: impl Fn(&Worker) -> Instant,
    check: &impl Fn() -> Result<(), E>,
) -> Result<Option<Answer>, E> {
    let Some(worker) = keeper::ready_or_soon() else {
        return Ok(None);
    };
    let started = Instant::now();
    let until = until(&worker);
    let backend = worker.backend().label();
    let raw = attended(until, check, move || {
        let picture = screen_picture_within(screen, part.area, worker.backend().longest_side());
        let picture = picture
            .inspect_err(|error| crate::log_info!("[Control] nothing to ground on: {error:#}"))
            .ok()?;
        answer(&worker, &picture, &prompt, until)
    })?;
    Ok(raw.flatten().map(|raw| Answer {
        raw,
        backend,
        elapsed_ms: started.elapsed().as_millis(),
    }))
}

fn answer(worker: &Arc<Worker>, picture: &[u8], prompt: &str, until: Instant) -> Option<String> {
    match worker.ask(picture, prompt, until) {
        Ok(raw) => Some(raw),
        Err(Unanswered::TooLate) => None,
        Err(Unanswered::Refused(error)) => {
            crate::log_info!("[Control] the local visual grounder gave no answer: {error:#}");
            None
        }
        Err(Unanswered::Hung(error)) => {
            crate::log_info!("[Control] the local visual grounder hangs: {error:#}");
            keeper::give_up(worker);
            None
        }
    }
}

fn piece_size(screen: Area) -> (i32, i32) {
    (
        PIECE.0.max(screen.width * 3 / 10),
        PIECE.1.max(screen.height / 2),
    )
}

fn is_near(screen: Screen, point: (i32, i32), hint: (i32, i32)) -> bool {
    let ((x, y), (hint_x, hint_y)) = (screen.to_model(point), screen.to_model(hint));
    f64::from(x - hint_x).hypot(f64::from(y - hint_y)) <= NEAR
}

#[cfg(test)]
mod tests;
