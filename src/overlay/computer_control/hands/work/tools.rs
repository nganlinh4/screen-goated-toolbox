//! Answering a request with any tool, reporting resolved targets, URL transitions,
//! and tab creation back to `sgt_control_core`.

use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sgt_control_core::types::{
    LookRequest, NativeCall, PlaybackAction, PlaybackRequest, ProgramRequest, ResolvedTargetInfo,
    SystemRequest, Work,
};

use super::super::program::{Bench, Made};
use super::super::{Job, Picture as Shot, Shown, Trouble, answer};
use super::super::{input, look, native, open, playback, program, system};
use super::focus::owned_tab_count;
use super::{RunMeta, Worker};
use crate::overlay::computer_control::eyes::{
    Eyes, Patience, Screen, View, front, screen_all, screen_in_use, wait_for_rest,
};
use crate::win_raii::lock_unpoisoned;

#[derive(Default)]
pub(super) struct ReportMeta {
    pub answer: Value,
    pub view: Option<View>,
    pub pictures: Vec<Shot>,
    pub resolved_targets: Vec<ResolvedTargetInfo>,
    pub from_url: Option<String>,
    pub to_url: Option<String>,
    pub new_tab: bool,
}

struct Served {
    body: Value,
    picture: Picture,
    pointer_mark: Option<(i32, i32)>,
    pictures: Vec<Shot>,
    resolved_targets: Vec<ResolvedTargetInfo>,
}

enum Picture {
    None,
    Part(Box<View>),
    Now(Option<Screen>),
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
            resolved_targets: Vec::new(),
        }
    }

    fn made(made: Made) -> Self {
        Self {
            pictures: made.pictures,
            ..Self::new(made.body, Picture::AtRest(Patience::PICTURE))
        }
    }

    fn acted(meta: RunMeta) -> Self {
        Self {
            body: meta.outcome.body,
            picture: Picture::Now(None),
            pointer_mark: meta.outcome.pointer_mark,
            pictures: meta.outcome.motion_frames,
            resolved_targets: meta.resolved_targets,
        }
    }
}

impl Worker {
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
            let meta = ReportMeta {
                answer: answer(0, 0, &[], Some(&trouble)),
                ..Default::default()
            };
            self.report(job, meta, open_jobs);
            return true;
        }
        if let Work::Playback(request) = &job.work {
            let body = self.execute_playback(request, bench);
            let is_done = body["status"] == "done";
            let meta = ReportMeta {
                answer: body,
                ..Default::default()
            };
            self.report(job, meta, open_jobs);
            return is_done;
        }
        let eyes = match eyes {
            Ok(eyes) => eyes,
            Err(error) => {
                sgt_control_core::trace_event!("event=batch_failed reason=screen_unavailable");
                let trouble = Trouble::Problem(
                    "screen_unavailable",
                    format!("cannot see the screen: {error:#}"),
                );
                let meta = ReportMeta {
                    answer: answer(0, 0, &[], Some(&trouble)),
                    ..Default::default()
                };
                self.report(job, meta, open_jobs);
                return true;
            }
        };
        let from_url = eyes.front_url();
        let tabs_before = from_url
            .as_ref()
            .and_then(|_| front())
            .and_then(|w| owned_tab_count(eyes, &w));
        let started = Instant::now();
        let mut served = self.serve_seen(eyes, bench, &job);
        let acted = started.elapsed();
        if let Picture::AtRest(patience) = served.picture {
            served.picture = Picture::Now(None);
            if let Ok(screen) = screen_in_use() {
                let _ = wait_for_rest(screen, patience, |d| self.reins.pause(d));
            }
        }
        let mut view = None;
        if let Err(why) = self.reins.check() {
            served.body["status"] = "stopped".into();
            served.body["because"] = why.reason().into();
        } else {
            view = match served.picture {
                Picture::Part(view) => Some(*view),
                Picture::Now(screen) => {
                    let follow_up = !matches!(job.work, Work::Look(_))
                        && served.body["status"] == "done"
                        && !sgt_control_core::hands_shared::is_doubtful(&served.body);
                    self.fresh_view(eyes, screen, served.pointer_mark, follow_up)
                }
                Picture::None | Picture::AtRest(_) => None,
            };
        }
        if !served.pictures.is_empty() {
            served.body["pictures"] = served.pictures.len().into();
        }
        let to_url = view
            .as_ref()
            .map_or_else(|| eyes.front_url(), |v| v.snapshot.url.clone());
        let tabs_after = tabs_before
            .and_then(|_| front())
            .and_then(|w| owned_tab_count(eyes, &w));
        sgt_control_core::trace_event!(
            "event=tool_timing acted_ms={} observation_ms={}",
            acted.as_millis(),
            started.elapsed().saturating_sub(acted).as_millis()
        );
        let new_tab =
            matches!((tabs_before, tabs_after), (Some(before), Some(after)) if after > before);
        crate::log_info!(
            "[Control] {} {} acted_ms={} total_ms={}",
            job.tool,
            sgt_control_core::trace::status(&served.body),
            acted.as_millis(),
            started.elapsed().as_millis()
        );
        let is_done = served.body["status"] == "done";
        self.report(
            job,
            ReportMeta {
                answer: served.body,
                view,
                pictures: served.pictures,
                resolved_targets: served.resolved_targets,
                from_url,
                to_url,
                new_tab,
            },
            open_jobs,
        );
        is_done
    }

    fn execute_playback(&self, request: &PlaybackRequest, bench: &mut Bench) -> Value {
        let direct = |name: &str| {
            playback::for_player(name, request.player.clone())
                .map(|req| playback::execute(&req, &self.reins))
                .unwrap_or_else(
                    || json!({ "status": "problem", "problem": "unsupported playback" }),
                )
        };
        match &request.action {
            PlaybackAction::Status => direct("status"),
            PlaybackAction::Play => direct("resume"),
            PlaybackAction::Pause => direct("pause"),
            PlaybackAction::Toggle => {
                let is_playing = playback::summary().is_some_and(|s| s.contains("is playing"));
                direct(if is_playing { "pause" } else { "resume" })
            }
            PlaybackAction::Next => playback::skip(playback::Track::Next, &self.reins),
            PlaybackAction::Previous => playback::skip(playback::Track::Previous, &self.reins),
            PlaybackAction::Stop => {
                use windows::Win32::UI::Input::KeyboardAndMouse::VK_MEDIA_STOP;
                match input::press_chords(&[vec![VK_MEDIA_STOP]], &self.reins) {
                    Ok(()) => json!({ "status": "done" }),
                    Err(trouble) => answer(0, 1, &[], Some(&trouble)),
                }
            }
            PlaybackAction::VolumeUp => system::run_by_id("volume_up", None, bench, &self.reins).0,
            PlaybackAction::VolumeDown => {
                system::run_by_id("volume_down", None, bench, &self.reins).0
            }
            PlaybackAction::Mute => {
                system::run_by_id("volume_toggle_mute", None, bench, &self.reins).0
            }
            PlaybackAction::SetVolume(pct) => {
                system::run_by_id("volume_set", Some(i64::from(*pct)), bench, &self.reins).0
            }
        }
    }

    fn serve_seen(&self, eyes: &Eyes, bench: &mut Bench, job: &Job) -> Served {
        match &job.work {
            Work::Steps(plan) => Served::acted(self.carry_out(eyes, plan, job)),
            Work::Batch(batch) => Served::acted(self.carry_out_batch(eyes, batch, job)),
            Work::Look(req) => self.look(eyes, req),
            Work::Read(passage) => Served::new(
                match self.reins.check() {
                    Ok(()) => eyes.read_page(passage),
                    Err(why) => answer(0, 1, &[], Some(&Trouble::Stopped(why))),
                },
                Picture::None,
            ),
            Work::Program(req) => {
                let win_req = convert_program(req);
                Served::made(bench.run(&win_req, Some(eyes), &self.reins))
            }
            Work::Native(calls) => {
                let win_calls = convert_native_calls(calls);
                Served::made(bench.carry_out(&win_calls, Some(eyes), &self.reins))
            }
            Work::OpenUrl(url) => {
                let body = open::execute_url(url, &self.reins);
                let is_done = body["status"] == "done";
                Served::new(body, Picture::after(is_done, Patience::OPENED))
            }
            Work::System(req) => {
                let (body, is_visual) = match parse_system_request(req) {
                    Ok(win_req) => system::execute(&win_req, &self.judge, bench, &self.reins),
                    Err(problem) => (json!({ "status": "problem", "problem": problem }), false),
                };
                let shows = is_visual && body["status"] == "done";
                Served::new(body, Picture::after(shows, Patience::OPENED))
            }
            Work::Playback(_) => unreachable!("served without the screen"),
        }
    }

    fn look(&self, eyes: &Eyes, request: &LookRequest) -> Served {
        let wanted = request.screen.and_then(|number| {
            screen_all()
                .into_iter()
                .find(|screen| screen.number == number)
        });
        let Some([left, top, right, bottom]) = request.area else {
            return Served::new(json!({ "status": "done" }), Picture::Now(wanted));
        };
        let region = look::Region {
            left,
            top,
            right,
            bottom,
        };
        let shown = lock_unpoisoned(&self.shown).clone();
        let part = wanted
            .map_or_else(screen_in_use, Ok)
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
        follow_up: bool,
    ) -> Option<View> {
        let screen = wanted.map_or_else(screen_in_use, Ok);
        match screen.and_then(|screen| eyes.observe(screen, pointer_mark, follow_up)) {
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

fn convert_program(req: &ProgramRequest) -> program::Request {
    let timeout_ms = req.timeout_ms.unwrap_or(60_000).clamp(1_000, 600_000);
    program::Request {
        purpose: String::new(),
        code: req.source.clone(),
        timeout: Duration::from_millis(timeout_ms),
    }
}

fn convert_native_calls(calls: &[NativeCall]) -> Vec<native::Call> {
    calls
        .iter()
        .map(|call| native::Call {
            name: call.name.clone(),
            with: call.args.clone(),
        })
        .collect()
}

fn parse_system_request(req: &SystemRequest) -> Result<system::Request, String> {
    let mut args = req.args.clone();
    if let Some(obj) = args.as_object_mut()
        && !obj.contains_key("request")
        && !req.action.trim().is_empty()
    {
        obj.insert("request".to_string(), json!(req.action));
    }
    if !args.is_object() {
        args = json!({ "request": req.action });
    }
    system::parse(&args)
}
