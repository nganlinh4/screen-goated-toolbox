use super::*;

fn thing(id: usize, kind: &str, name: &str) -> ControlSummary {
    ControlSummary {
        id,
        name: name.to_string(),
        kind: kind.to_string(),
        area: Area {
            left: 10,
            top: 20 * id as i32,
            width: 30,
            height: 10,
        },
        x: 5,
        y: 6,
        actionable: true,
        ..ControlSummary::default()
    }
}

fn answers(likely: &[f64], more: Value) -> Answers {
    let mut all = json!({ "beside": { "noul": 0.03 }, "more": { "noul": 0.05 } });
    for (at, p) in likely.iter().enumerate() {
        all[format!("thing{at}")] = json!({ "noul": p });
    }
    for (key, value) in more.as_object().unwrap() {
        all[key] = value.clone();
    }
    Answers::from_value(all)
}

fn chosen(at: usize, sure: f64) -> Value {
    json!({ "choice": format!("n{at:03}"), "confidence": sure })
}

fn done(ability: Ability, likely: &[f64], more: Value) -> Done {
    let (one, two) = (thing(1, "picture", "One"), thing(2, "picture", "Two"));
    let folders = vec![("Desktop".into(), "/desktop".into())];
    done_with(ability, &answers(likely, more), &[&one, &two], 4, &folders)
}

#[test]
fn a_doubt_about_one_thing_leaves_the_whole_wish_alone() {
    let unsaid = json!({ "choice": "z", "confidence": 0.9 });
    let way = json!({ "way": unsaid, "colour": unsaid });
    let (work, summary) = done(Ability::Mark, &[0.95, 0.9], way.clone()).unwrap();
    assert_eq!(summary, "mark \"One\", \"Two\" with box");
    let Work::Native(calls) = work else {
        panic!("the app does it");
    };
    assert_eq!((calls.len(), calls[0].name.as_str()), (1, "mark"));
    assert_eq!(calls[0].args["things"][1]["Top"], 40);
    assert!(done(Ability::Mark, &[0.95, 0.4], way.clone()).is_none());
    assert!(done(Ability::Mark, &[0.1, 0.1], way.clone()).is_none());
    let mut red = way.clone();
    red["colour"] = chosen(0, 0.99);
    let (work, _) = done(Ability::Mark, &[0.95, 0.1], red.clone()).unwrap();
    assert!(matches!(work, Work::Native(calls) if calls[0].args["color"] == "red"));
    red["colour"] = chosen(4, 0.99);
    assert!(done(Ability::Mark, &[0.95, 0.1], red).is_none());
    for left_over in ["beside", "more"] {
        let mut more = way.clone();
        more[left_over] = json!({ "noul": 0.7 });
        assert!(done(Ability::Mark, &[0.95, 0.1], more).is_none());
    }
}

#[test]
fn one_thing_is_pressed_only_when_it_says_what_is_wanted() {
    let sure = |named: f64, only_reads: f64| json!({ "exact": { "noul": 0.95 }, "named": { "noul": named }, "only_reads": { "noul": only_reads } });
    let pressed = done(Ability::Press, &[0.02, 0.97], sure(0.8, 0.1)).unwrap();
    assert_eq!(pressed.1, "click \"Two\"");
    assert!(done(Ability::Press, &[0.02, 0.97], sure(0.8, 0.4)).is_none());
    assert!(done(Ability::Press, &[0.02, 0.97], sure(0.1, 0.1)).is_none());
    assert!(done(Ability::Press, &[0.9, 0.97], sure(0.8, 0.1)).is_none());
}

#[test]
fn files_go_only_where_the_user_said() {
    let to = |answer: Value| done(Ability::Save, &[0.9, 0.0], json!({ "way": answer }));
    assert!(to(chosen(0, 0.95)).unwrap().1.ends_with("in Desktop"));
    assert!(to(chosen(0, 0.5)).is_none());
    assert!(to(json!({ "choice": "z", "confidence": 0.9 })).is_none());
}

#[test]
fn windows_that_are_not_meant_stay_as_they_are() {
    let windows = ["A".to_string(), "B".to_string(), "C".to_string()];
    let arranged = |changes: [Value; 3]| {
        let mut all = json!({ "beside": { "noul": 0.02 } });
        for (at, change) in changes.into_iter().enumerate() {
            all[format!("window{at}")] = change;
        }
        super::arranged(&Answers::from_value(all), &windows, &[7, 8, 9])
    };
    let (work, summary) = arranged([chosen(0, 0.9), chosen(2, 0.9), chosen(9, 0.95)]).unwrap();
    assert_eq!(
        summary,
        "windows \"B\": the left half of the screen; \"C\": closed"
    );
    let Work::Native(calls) = work else {
        panic!("the app does it");
    };
    assert_eq!(calls[0].args["part"], "left");
    assert_eq!(calls[1].args["things"][0]["Handle"], 9);
    assert!(arranged([chosen(0, 0.9), chosen(2, 0.6), chosen(0, 0.9)]).is_none());
    assert!(arranged([chosen(0, 0.9), chosen(0, 0.9), chosen(0, 0.9)]).is_none());
}

#[test]
fn host_capabilities_gate_overlay_and_multi_window_abilities() {
    let android_caps = HostCapabilities {
        platform: "android".into(),
        has_overlay: false,
        has_multi_window: false,
        ..HostCapabilities::default()
    };
    assert!(Ability::Press.supported_by(&android_caps));
    assert!(!Ability::Mark.supported_by(&android_caps));
    assert!(!Ability::Display.supported_by(&android_caps));
    assert!(!Ability::Copy.supported_by(&android_caps));
    assert!(!Ability::Save.supported_by(&android_caps));
    assert!(!Ability::Arrange.supported_by(&android_caps));

    let desktop_caps = HostCapabilities {
        platform: "windows".into(),
        has_overlay: true,
        has_multi_window: true,
        ..HostCapabilities::default()
    };
    for ab in [
        Ability::Mark,
        Ability::Display,
        Ability::Copy,
        Ability::Save,
        Ability::Press,
        Ability::Arrange,
    ] {
        assert!(ab.supported_by(&desktop_caps));
    }
}
