use std::collections::VecDeque;
use std::sync::Mutex;

use anyhow::anyhow;

use super::super::sample_view;
use super::open::MOST_UNCHANGED;
use super::*;
use crate::overlay::computer_control::eyes::{Passage, Screen};

/// What a round was given that decides how it thinks.
#[derive(Clone)]
struct Given {
    context: String,
    record: String,
    added: Vec<String>,
    failures: usize,
    unchanged: usize,
    repeats: usize,
    has_turn: bool,
    is_proven: bool,
    steps: Vec<String>,
    second_look: bool,
    has_picture: bool,
    has_zoom: bool,
    screen: Option<Screen>,
}

const START: &str = "https://pages.example/start";

fn page_view(shade: u8, url: &str) -> View {
    let mut view = sample_view(shade);
    view.snapshot.url = Some(url.to_string());
    view
}

type Script = Arc<Mutex<VecDeque<Result<Next>>>>;

/// A job whose rounds answer from a script. Each looks itself if it has to.
struct Rehearsed {
    project: Project,
    given: Arc<Mutex<Vec<Given>>>,
}

fn rehearse(script: Vec<Result<Next>>) -> Rehearsed {
    let script: Script = Arc::new(Mutex::new(script.into()));
    let given = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&given);
    let core = move |input: CoreInput, _: &Cancel| {
        seen.lock().unwrap().push(Given {
            context: input.context,
            record: input.record,
            added: input.added,
            failures: input.failures,
            unchanged: input.unchanged,
            repeats: input.repeats,
            has_turn: input.turn.is_some(),
            is_proven: input.is_proven,
            steps: input.steps,
            second_look: input.second_look,
            has_picture: input.view.is_some(),
            has_zoom: input.zoom.is_some(),
            screen: input.screen,
        });
        CoreOutput {
            next: script
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(Next::Finished("over".to_string()))),
            seen: "a sight".to_string(),
            view: Some(page_view(0, START)),
        }
    };
    let mut project = Project::with_core(Judge::new(String::new()), Arc::new(core));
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
        self.project.reported(Report {
            call: String::new(),
            tool: String::new(),
            answer,
            view,
            extra_frames: Vec::new(),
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

fn done() -> Value {
    json!({ "status": "done" })
}

#[test]
fn a_picture_from_before_a_step_never_judges_that_step() {
    let mut job = rehearse(vec![act("run_command", true), act("do", true)]);
    assert!(job.act().view.is_some());
    job.report(json!({ "status": "done", "stdout": "made it" }), None);
    job.act();
    assert!(!job.round(1).has_picture, "it has to look again");
    assert!(job.round(1).record.contains("made it"));
    job.report(done(), Some(sample_view(200)));
    job.told();
    assert!(
        job.round(2).has_picture,
        "the report's own picture is fresh"
    );
}

#[test]
fn a_picture_that_had_to_wait_is_taken_again() {
    let mut job = rehearse(vec![act("do", true)]);
    job.act();
    job.project.reports_wait();
    job.report(done(), Some(sample_view(200)));
    job.told();
    assert!(!job.round(1).has_picture);
}

#[test]
fn work_without_the_hands_is_followed_by_a_new_look() {
    let mut job = rehearse(vec![Ok(Next::Note("- search => found".to_string()))]);
    job.told();
    assert!(!job.round(1).has_picture);
    assert!(job.round(1).record.contains("found"));
}

#[test]
fn a_closer_look_keeps_its_monitor() {
    let mut job = rehearse(vec![act("look", true)]);
    job.act();
    let mut crop = sample_view(0);
    crop.screen.number = 2;
    let other = crop.screen;
    job.report(json!({ "status": "done", "zoomed": true }), Some(crop));
    job.told();
    let round = job.round(1);
    assert!(round.has_zoom && !round.has_picture);
    assert_eq!(round.screen, Some(other));
}

#[test]
fn a_step_that_had_an_effect_is_no_failure_and_success_ends_a_row_of_them() {
    let doubtful = json!({ "status": "done", "notes": [
        "step 1: nothing has that name, so the place you gave was used"
    ]});
    let mut job = rehearse(vec![act("do", true), act("do", true), act("do", true)]);
    job.act();
    job.report(doubtful.clone(), Some(sample_view(0)));
    job.act();
    assert_eq!((job.round(1).failures, job.round(1).unchanged), (1, 1));
    job.report(doubtful, Some(sample_view(200)));
    job.act();
    assert_eq!((job.round(2).failures, job.round(2).unchanged), (0, 0));
}

#[test]
fn a_step_that_runs_again_and_again_is_pointed_out() {
    let mut job = rehearse((0..3).map(|_| act("do", true)).collect());
    for brightness in [0, 200, 0] {
        job.act();
        job.report(done(), Some(sample_view(brightness)));
    }
    job.told();
    let repeats: Vec<usize> = (0..4).map(|at| job.round(at).repeats).collect();
    assert_eq!(repeats, [0, 0, 1, 2], "the first run repeats nothing");
    assert!(!job.round(1).record.contains("has now run"));
    assert!(job.round(3).record.contains("has now run 3 times"));
}

#[test]
fn progress_says_that_the_task_is_not_over() {
    let mut job = rehearse(vec![act("do", true)]);
    job.act();
    let progress = job.project.progress().unwrap();
    assert!(
        progress.starts_with("Not finished yet: the goal"),
        "{progress}"
    );
}

#[test]
fn looking_closer_does_not_hide_that_nothing_changes() {
    let mut script = Vec::new();
    for _ in 0..MOST_UNCHANGED {
        script.push(act("do", true));
        script.push(act("look", true));
    }
    let mut job = rehearse(script);
    for _ in 0..MOST_UNCHANGED - 1 {
        job.act();
        job.report(done(), Some(sample_view(0)));
        job.act();
        job.report(
            json!({ "status": "done", "zoomed": true }),
            Some(sample_view(0)),
        );
    }
    job.act();
    job.report(done(), Some(sample_view(0)));
    assert_eq!(job.told().answer["status"], "unverified");
}

#[test]
fn a_single_native_step_ends_the_job_with_what_it_found() {
    let mut job = rehearse(vec![act("system", false)]);
    job.act();
    job.report(json!({ "status": "done", "percent": 35 }), None);
    let told = job.told();
    assert_eq!(
        (told.call.as_str(), &told.answer["status"]),
        ("first", &json!("done"))
    );
    assert!(
        told.answer["result"]
            .as_str()
            .unwrap()
            .contains("percent: 35")
    );
    assert!(!job.project.is_busy());
}

#[test]
fn what_the_user_adds_joins_the_running_task_and_its_call_gets_the_result() {
    let mut job = rehearse(vec![act("window", false)]);
    job.act();
    assert_eq!(
        job.project
            .extend("second".to_string(), "and this too", String::new())
            .as_deref(),
        Some("first")
    );
    // The same words again add nothing.
    job.project
        .extend("third".to_string(), "and this too", String::new());
    job.report(done(), None);
    assert_eq!(job.told().call, "third");
    assert_eq!(job.round(1).added, ["and this too"]);
}

#[test]
fn a_decision_made_without_the_latest_words_is_dropped() {
    let mut job = rehearse(vec![act("do", true), act("do", true)]);
    while job.given.lock().unwrap().is_empty() {
        std::thread::yield_now();
    }
    job.project.extend(
        "second".to_string(),
        "a correction",
        "the latest words".to_string(),
    );
    job.act();
    assert_eq!(job.given.lock().unwrap().len(), 2);
    assert_eq!(job.round(1).added, ["a correction"]);
    assert_eq!(job.round(1).context, "the latest words");
}

#[test]
fn visible_work_gets_a_second_look_once() {
    let mut job = rehearse(vec![
        act("do", true),
        Ok(Next::Faulty("a part is missing".to_string())),
        act("do", true),
    ]);
    for _ in 0..2 {
        job.act();
        job.report(done(), Some(sample_view(200)));
    }
    job.told();
    assert!(!job.round(0).second_look);
    assert!(job.round(1).second_look);
    assert!(!job.round(3).second_look, "it sends work back only once");
    assert!(job.round(2).record.contains("a part is missing"));
    assert!(job.round(2).record.contains("Seen: a sight"));
}

fn steps(plan: Value, verify_after: bool) -> Result<Next> {
    let plan = json!({ "steps": [plan] });
    Ok(Next::Act {
        job: String::new(),
        tool: "do",
        work: Work::Steps(crate::overlay::computer_control::steps::parse(&plan).unwrap()),
        summary: "a step".to_string(),
        verify_after,
    })
}

fn scroll(verify_after: bool) -> Result<Next> {
    steps(
        json!({ "action": "scroll", "direction": "up" }),
        verify_after,
    )
}

fn click() -> Result<Next> {
    steps(json!({ "action": "click", "target": "A" }), true)
}

#[test]
fn a_scroll_is_over_only_when_the_view_moved() {
    let mut job = rehearse(vec![scroll(false)]);
    job.act();
    job.report(done(), Some(sample_view(200)));
    assert_eq!(job.told().answer["status"], "done");
    assert_eq!(
        job.given.lock().unwrap().len(),
        1,
        "nobody had to look again"
    );

    let mut job = rehearse(vec![scroll(false)]);
    job.act();
    job.report(done(), Some(sample_view(0)));
    job.told();
    let round = job.round(1);
    assert!(!round.is_proven);
    assert!(round.record.contains("Nothing on the screen changed"));
}

#[test]
fn a_step_with_a_certain_effect_may_end_the_task_at_once() {
    let mut job = rehearse(vec![scroll(true), click()]);
    for _ in 0..2 {
        job.act();
        job.report(done(), Some(sample_view(200)));
    }
    job.told();
    assert!(job.round(1).is_proven);
    assert!(job.round(1).steps[0].contains("The view moved"));
    assert!(!job.round(2).is_proven, "a click has to be looked at");
}

#[test]
fn a_step_that_can_miss_is_looked_at_whatever_the_core_expects() {
    let unseen = json!({ "action": "click", "target": "A" });
    let mut job = rehearse(vec![steps(unseen, false)]);
    job.act();
    job.report(done(), Some(sample_view(200)));
    job.told();
    assert_eq!(job.given.lock().unwrap().len(), 2);
    assert!(!job.round(1).is_proven);
}

#[test]
fn keys_end_the_task_only_after_a_change_that_the_core_expected() {
    let keys = |verify_after| steps(json!({ "action": "press", "text": "f5" }), verify_after);
    let mut job = rehearse(vec![keys(false), keys(true), keys(false)]);
    for shade in [200, 200, 0] {
        job.act();
        job.report(done(), Some(sample_view(shade)));
    }
    job.told();
    let proven: Vec<bool> = (1..4).map(|at| job.round(at).is_proven).collect();
    assert_eq!(
        proven,
        [true, false, false],
        "nothing changed the last time"
    );
    assert!(job.round(1).steps[0].contains("The screen changed"));
}

#[test]
fn a_step_that_opened_another_page_is_judged_once() {
    const OTHER: &str = "https://pages.example/other";
    let mut job = rehearse(vec![click(), click(), act("read", true)]);
    for url in [START, OTHER, OTHER] {
        job.act();
        job.report(done(), Some(page_view(200, url)));
    }
    job.told();
    assert!(!job.round(1).has_turn, "it stayed on the page");
    assert!(job.round(2).has_turn);
    assert!(job.round(2).record.contains(OTHER));
    assert!(!job.round(3).has_turn, "reading opens nothing");
}

#[test]
fn finished_work_is_told_together_with_its_steps() {
    let mut job = rehearse(vec![act("do", true)]);
    job.act();
    job.report(done(), Some(sample_view(200)));
    let told = job.told();
    assert_eq!(told.answer["status"], "done");
    let steps = told.answer["steps_taken"].as_array().unwrap();
    assert!(steps[0].as_str().unwrap().contains("do something"));
}

#[test]
fn a_service_that_refuses_once_does_not_end_the_task() {
    let mut job = rehearse(vec![Err(anyhow!("overloaded")), act("do", true)]);
    assert_eq!(job.act().tool, "do");
    let mut job = rehearse((0..=MOST_STUMBLES).map(|_| Err(anyhow!("gone"))).collect());
    let told = job.told();
    assert_eq!(told.answer["status"], "problem");
    assert!(told.answer["problem"].as_str().unwrap().contains("gone"));
}

#[test]
fn a_takeover_ends_the_task_and_is_told() {
    let mut job = rehearse(vec![act("do", true)]);
    job.act();
    job.project.stop(Stopped::EscapePressed);
    let told = job.told();
    assert_eq!(told.answer["status"], "stopped");
    assert_eq!(told.call, "first");
    assert!(!job.project.is_busy());
}

#[test]
fn too_many_failures_in_a_row_end_the_task() {
    let script = (0..20)
        .map(|_| Ok(Next::Unusable("no such thing".to_string())))
        .collect();
    let mut job = rehearse(script);
    let told = job.told();
    assert_eq!(told.answer["status"], "unverified");
    assert_eq!(job.given.lock().unwrap().len(), MOST_FAILURES + 1);
    assert_eq!(
        told.answer["history"].as_array().unwrap().len(),
        TOLD_ENTRIES
    );
}
