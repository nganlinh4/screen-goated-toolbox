mod control_tests;
mod loop_tests;
mod round4_tests;
mod round5_tests;
mod stubs;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::open::MOST_UNCHANGED;
use super::*;
use crate::steps;
use crate::types::{Area, PageText, Passage, ResolvedTargetInfo, Screen, View};
use stubs::{sample_view, stub_host};

const START: &str = "https://pages.example/start";
const OTHER: &str = "https://pages.example/other";

#[derive(Clone)]
struct Given {
    context: String,
    record: String,
    completed_fingerprints: Vec<u128>,
    added: Vec<String>,
    failures: usize,
    unchanged: usize,
    repeats: usize,
    has_turn: bool,
    rejected_targets: Vec<RejectedTarget>,
    is_proven: bool,
    steps: Vec<String>,
    second_look: bool,
    has_picture: bool,
    has_zoom: bool,
    screen: Option<Screen>,
}

fn page_view(shade: u8, url: &str) -> View {
    let mut view = sample_view(shade);
    view.snapshot.url = Some(url.to_string());
    view
}

type ScriptItem = (Result<Next>, Option<RejectedTarget>);

struct Rehearsed {
    project: Project,
    given: Arc<Mutex<Vec<Given>>>,
}

fn rehearse_with_rejects(script: Vec<ScriptItem>) -> Rehearsed {
    let script = Arc::new(Mutex::new(VecDeque::from(script)));
    let given = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&given);
    let core = move |input: CoreInput, _: &Cancel| {
        seen.lock().unwrap().push(Given {
            context: input.context,
            record: input.record,
            completed_fingerprints: input.completed_fingerprints,
            added: input.added,
            failures: input.failures,
            unchanged: input.unchanged,
            repeats: input.repeats,
            has_turn: input.turn.is_some(),
            rejected_targets: input.rejected_targets,
            is_proven: input.is_proven,
            steps: input.steps,
            second_look: input.second_look,
            has_picture: input.view.is_some(),
            has_zoom: input.zoom.is_some(),
            screen: input.screen,
        });
        let (next, rejected) = script
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| (Ok(Next::Finished("over".to_string())), None));
        CoreOutput {
            next,
            seen: "a sight".to_string(),
            view: Some(page_view(0, START)),
            rejected,
            pre_vet_answered: false,
            changes_state: false,
        }
    };
    let host = stub_host();
    let judge = Judge::new(String::new(), Arc::clone(&host.transport));
    let mut project = Project::with_core(host, judge, Arc::new(core));
    project.start(
        Task {
            call: "first".to_string(),
            goal: "the goal".to_string(),
            context: String::new(),
            begun: None,
        },
        None,
    );
    Rehearsed { project, given }
}

fn rehearse(script: Vec<Result<Next>>) -> Rehearsed {
    rehearse_with_rejects(script.into_iter().map(|next| (next, None)).collect())
}

impl Rehearsed {
    fn next(&mut self) -> Move {
        let started = Instant::now();
        loop {
            if let Some(next) = self.project.next() {
                return next;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "nothing came");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn act(&mut self) -> Round {
        match self.next() {
            Move::Act(round) => *round,
            Move::Tell(told) => panic!("over too early: {}", told.answer),
        }
    }

    fn told(&mut self) -> Told {
        match self.next() {
            Move::Tell(told) => *told,
            Move::Act(round) => panic!("goes on with {}", round.tool),
        }
    }

    fn report(&mut self, answer: Value, view: Option<View>) {
        self.report_with(answer, view, Vec::new(), None, None);
    }

    fn report_with(
        &mut self,
        answer: Value,
        view: Option<View>,
        resolved_targets: Vec<ResolvedTargetInfo>,
        from_url: Option<String>,
        to_url: Option<String>,
    ) {
        self.project.reported(Report {
            call: String::new(),
            tool: String::new(),
            answer,
            view,
            pictures: Vec::new(),
            resolved_targets,
            from_url,
            to_url,
            new_tab: false,
        });
    }

    fn round(&self, at: usize) -> Given {
        self.given.lock().unwrap()[at].clone()
    }
}

fn act(tool: &'static str, verify_after: bool) -> Result<Next> {
    Ok(Next::Act {
        job: "Work".to_string(),
        tool,
        work: Work::Read(Passage::default()),
        summary: format!("{tool} something"),
        verify_after,
    })
}

fn step_act(plan: Value, verify_after: bool) -> Result<Next> {
    let plan = json!({ "steps": [plan] });
    Ok(Next::Act {
        job: String::new(),
        tool: "do",
        work: Work::Steps(steps::parse(&plan).unwrap()),
        summary: "a step".to_string(),
        verify_after,
    })
}

fn done() -> Value {
    json!({ "status": "done" })
}

#[test]
fn bug1_actionless_done_reviews_only_visibility_claims_on_offscreen_pages() {
    let vis = PageText::from_visible_only("Top heading");
    let off = PageText::from_visible_and_full("Top", "Top\nFar below item", 18, false);
    assert!(!core::should_review(false, false, Some(&vis), true));
    assert!(core::should_review(true, false, Some(&vis), false));
    assert!(!core::should_review(true, true, Some(&vis), true));
    assert!(!core::should_review(false, false, Some(&off), false));
    assert!(core::should_review(false, false, Some(&off), true));
    assert!(!core::should_review(false, true, Some(&off), true));
}

#[test]
fn bug2_detour_increments_failures_survives_back_and_surfaces_rejected_targets() {
    let rejected = RejectedTarget {
        from_url: Some(START.to_string()),
        resolved_name: "Wrong Link".to_string(),
        resolved_kind: "link".to_string(),
        owner: Some("Card 1".to_string()),
        mark: Some("node-4".to_string()),
        area: Some(Area {
            left: 10,
            top: 20,
            width: 80,
            height: 30,
        }),
        model_point: Some((120.0, 220.0)),
        dest_url: Some(OTHER.to_string()),
        reason: "opened wrong page".to_string(),
    };
    let mut job = rehearse_with_rejects(vec![
        (
            step_act(
                json!({ "action": "click", "target": "Wrong Link", "x": 120, "y": 220 }),
                true,
            ),
            None,
        ),
        (
            detour::back("windows").map_err(|e| anyhow!(e)),
            Some(rejected.clone()),
        ),
        (act("do", true), None),
    ]);
    job.act();
    job.report_with(
        done(),
        Some(page_view(200, OTHER)),
        vec![ResolvedTargetInfo {
            name: "Wrong Link".into(),
            kind: "link".into(),
            owner: Some("Card 1".into()),
            mark: Some("node-4".into()),
            model_point: Some((120.0, 220.0)),
            ..ResolvedTargetInfo::default()
        }],
        Some(START.into()),
        Some(OTHER.into()),
    );
    let back_round = job.act();
    assert_eq!(back_round.rejected_targets, vec![rejected.clone()]);
    assert!(job.round(1).has_turn);

    // detour::back() reports done + screen changed, yet failures MUST remain >= 1!
    job.report(done(), Some(page_view(50, START)));
    let next_round = job.act();
    assert_eq!(next_round.rejected_targets, vec![rejected.clone()]);
    let round2 = job.round(2);
    assert!(round2.failures >= 1, "failures must survive detour::back()");
    assert_eq!(round2.rejected_targets, vec![rejected.clone()]);

    let host = stub_host();
    let sample_input = CoreInput {
        judge: Judge::new(String::new(), Arc::clone(&host.transport)),
        transport: host.transport,
        eyes: host.eyes,
        stage: host.stage,
        runtime: host.runtime,
        goal: "open right entry".into(),
        added: Vec::new(),
        context: String::new(),
        record: String::new(),
        completed_fingerprints: Vec::new(),
        round: 3,
        max_rounds: 16,
        failures: round2.failures,
        unchanged: 0,
        repeats: 0,
        turn: None,
        rejected_targets: round2.rejected_targets,
        is_proven: false,
        steps: Vec::new(),
        output: None,
        view: None,
        screen: None,
        zoom: None,
        pictures: Vec::new(),
        second_look: false,
        was_corrected: false,
        wait_first: Duration::ZERO,
    };
    let text = core::situation(&sample_input);
    assert!(text.contains("Rejected targets"));
    assert!(text.contains("Wrong Link"));
    assert!(text.contains(OTHER));
}
