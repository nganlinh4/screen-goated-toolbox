use super::*;

#[test]
fn a_picture_from_before_a_step_never_judges_that_step() {
    let mut job = rehearse(vec![act("run_program", true), act("do", true)]);
    assert!(job.act().view.is_some());
    job.report(json!({ "status": "done", "output": "made it" }), None);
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
    assert!(job.round(3).record.contains("has now been tried 3 times"));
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
    let mut job = rehearse(vec![act("system", false)]);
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

#[test]
fn round3_f9_project_tracks_only_succeeded_system_fingerprints_without_leaking_args() {
    let sys_act = |text: &str| {
        Ok(Next::Act {
            job: "Clipboard".to_string(),
            tool: "system",
            work: Work::System(crate::types::SystemRequest {
                action: "clipboard_set".to_string(),
                args: json!({
                    "request": "clipboard_set",
                    "action_id": "clipboard_set",
                    "text": text,
                }),
            }),
            summary: "system \"clipboard_set\"".to_string(),
            verify_after: true,
        })
    };
    let secret = "secret-value-123";
    let mut job = rehearse(vec![sys_act(secret), sys_act(secret)]);
    let first = job.act();
    let expected_fp = fingerprint::of_work(first.tool, &first.work);

    job.report(json!({ "status": "problem", "problem": "denied" }), None);
    job.act();
    assert!(
        job.round(1).completed_fingerprints.is_empty(),
        "failed system step must not mark fingerprint completed"
    );

    job.report(done(), None);
    job.told();
    assert_eq!(job.round(2).completed_fingerprints, vec![expected_fp]);
    assert!(
        !job.round(2).record.contains(secret),
        "record must not leak private system argument"
    );
}
