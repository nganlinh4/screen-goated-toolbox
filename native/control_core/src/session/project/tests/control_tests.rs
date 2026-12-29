use super::*;

fn scroll(verify_after: bool) -> Result<Next> {
    step_act(
        json!({ "action": "scroll", "direction": "up" }),
        verify_after,
    )
}

fn click() -> Result<Next> {
    step_act(json!({ "action": "click", "target": "A" }), true)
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
fn missing_after_view_is_not_proof_of_scroll() {
    let mut job = rehearse(vec![scroll(false)]);
    job.act();
    job.report(done(), None);
    job.told();
    assert!(!job.round(1).is_proven);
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
    let mut job = rehearse(vec![step_act(unseen, false)]);
    job.act();
    job.report(done(), Some(sample_view(200)));
    job.told();
    assert_eq!(job.given.lock().unwrap().len(), 2);
    assert!(!job.round(1).is_proven);
}

#[test]
fn keys_need_visual_verification_even_when_pixels_change() {
    let keys = |verify_after| step_act(json!({ "action": "press", "text": "f5" }), verify_after);
    let mut job = rehearse(vec![keys(false), keys(true), keys(false)]);
    for shade in [200, 200, 0] {
        job.act();
        job.report(done(), Some(sample_view(shade)));
    }
    job.told();
    let proven: Vec<bool> = (1..4).map(|at| job.round(at).is_proven).collect();
    assert_eq!(proven, [false, false, false]);
    assert!(job.round(1).steps[0].contains("The screen changed"));
}

#[test]
fn a_step_that_opened_another_page_is_judged_once() {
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
