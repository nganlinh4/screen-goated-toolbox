use serde_json::json;

use super::*;

#[test]
fn a_long_list_never_hides_the_text() {
    let links: Vec<Value> = (0..200)
        .map(|number| json!({ "name": "n".repeat(100), "place": number }))
        .collect();
    let text = "a line of the page. ".repeat(400);
    let answer = json!({ "status": "done", "links": links, "text": text, "url": "u" });
    let entry = entry("read", &answer);
    assert!(entry.starts_with("- read => done. url: u\ntext: a line"));
    assert!(entry.contains(text.trim()));
    assert!(entry.contains("of 200 shown]"));
    assert!(entry.chars().count() < LATEST_CHARS + 200);
}

#[test]
fn what_was_left_out_is_said() {
    let answer = json!({ "status": "done", "output": "x".repeat(40_000), "took_seconds": 2 });
    let entry = entry("run", &answer);
    assert!(entry.contains("took_seconds: 2"));
    assert!(entry.contains("of 40000 characters shown]"));
}

#[test]
fn a_batch_says_how_far_it_came() {
    let answer = json!({
        "status": "problem", "finished_steps": 1, "of": 3,
        "problem": "no such name", "notes": ["step 1: it was on already"]
    });
    let entry = entry("three steps", &answer);
    assert!(entry.starts_with("- three steps => problem after 1 of 3 steps. "));
    assert!(entry.contains("no such name") && entry.contains("on already"));
}

#[test]
fn a_finished_request_passes_its_values_on() {
    let answer = json!({ "status": "done", "percent": 35, "muted": false });
    assert_eq!(
        result("system", &answer),
        "system: muted: false; percent: 35"
    );
    assert_eq!(
        result("scroll", &json!({ "status": "done" })),
        "Completed: scroll"
    );
    let program = json!({ "status": "done", "output": "7", "program": "3 + 4" });
    assert_eq!(result("add", &program), "add: output: 7");
    assert!(entry("add", &program).contains("3 + 4"));
}

#[test]
fn old_entries_shrink_but_stay() {
    let mut record = Record::starting_with(Some("the very first".to_string()));
    for number in 0..15 {
        record.add("", format!("{number} {}", "y".repeat(5_000)), None, false);
    }
    let all = record.in_full();
    assert!(all.starts_with("the very first\n0 yyy"));
    assert!(all.contains(&"y".repeat(5_000)));
    assert!(all.chars().count() < 5_100 + 2 * 4_100 + 13 * 700);
    assert_eq!(record.brief(3).len(), 3);
}

#[test]
fn what_a_round_saw_stays_for_later_rounds_but_is_not_told() {
    let mut record = Record::default();
    record.add(
        "the total is 42",
        "- click => done".to_string(),
        None,
        false,
    );
    assert_eq!(record.in_full(), "- Seen: the total is 42\n- click => done");
    assert_eq!(record.brief(1), ["- click => done"]);
}

#[test]
fn the_same_step_is_counted_whatever_came_of_it() {
    let mut record = Record::default();
    for status in ["done", "problem"] {
        record.add(
            "",
            entry("press a", &json!({ "status": status })),
            None,
            status == "problem",
        );
    }
    record.add(
        "",
        entry("press ab", &json!({ "status": "done" })),
        None,
        false,
    );
    assert_eq!((record.times("press a"), record.times("press")), (2, 0));
}

#[test]
fn the_latest_words_are_kept() {
    assert_eq!(keep_end("first and last", 4), "…last");
    assert_eq!(keep_end("all", 4), "all");
}

#[test]
fn productive_clicks_at_same_spot_do_not_count_as_repeats() {
    let mut record = Record::default();
    let target = AttemptTarget {
        from_url: Some("https://example.test/page".into()),
        mark: Some("ctrl-next".into()),
        area: Some(Area {
            left: 100,
            top: 200,
            width: 60,
            height: 30,
        }),
        model_point: Some((200.0, 300.0)),
    };
    for i in 1..=3 {
        record.add(
            "",
            entry(
                &format!("click next page {i}"),
                &json!({ "status": "done" }),
            ),
            Some(target.clone()),
            false,
        );
        assert_eq!(
            record.times_or_same_spot(
                "click next arrow",
                Some("https://example.test/page"),
                None,
                Some((204.0, 302.0))
            ),
            0
        );
    }
}

#[test]
fn unproductive_or_detoured_clicks_at_same_spot_count_as_repeats() {
    let mut record = Record::default();
    let target = AttemptTarget {
        from_url: Some("https://example.test/page".into()),
        mark: Some("ctrl-9".into()),
        area: Some(Area {
            left: 100,
            top: 200,
            width: 60,
            height: 30,
        }),
        model_point: Some((200.0, 300.0)),
    };
    record.add(
        "",
        entry("click first label", &json!({ "status": "done" })),
        Some(target.clone()),
        true,
    );

    assert_eq!(
        record.times_or_same_spot(
            "click completely different wording",
            Some("https://example.test/page"),
            None,
            Some((212.0, 308.0))
        ),
        1
    );
    let same_mark = ResolvedTargetInfo {
        mark: Some("ctrl-9".into()),
        ..ResolvedTargetInfo::default()
    };
    assert_eq!(
        record.times_or_same_spot(
            "reworded again",
            Some("https://example.test/page"),
            Some(&same_mark),
            Some((800.0, 800.0))
        ),
        1
    );
    assert_eq!(
        record.times_or_same_spot(
            "different url",
            Some("https://example.test/other"),
            Some(&same_mark),
            Some((200.0, 300.0))
        ),
        0
    );
    assert_eq!(
        record.times_or_same_spot(
            "far away on same url",
            Some("https://example.test/page"),
            None,
            Some((600.0, 600.0))
        ),
        0
    );

    // A productive click later flagged as a detour counts as a repeat too.
    let mut detoured = Record::default();
    detoured.add(
        "",
        entry("click link", &json!({ "status": "done" })),
        Some(target),
        false,
    );
    assert_eq!(
        detoured.times_or_same_spot(
            "click other label at same spot",
            Some("https://example.test/page"),
            None,
            Some((200.0, 300.0))
        ),
        0
    );
    detoured.mark_last_detoured();
    assert_eq!(
        detoured.times_or_same_spot(
            "click other label at same spot",
            Some("https://example.test/page"),
            None,
            Some((200.0, 300.0))
        ),
        1
    );
}
