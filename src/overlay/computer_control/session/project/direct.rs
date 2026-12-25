//! What the judge does by itself with the native functions: mark, show, copy or
//! save what is in view, press one thing, arrange the windows. It takes two short
//! requests, about 0.8 seconds together, and leaves alone what it is not sure of.
//!
//! ```text
//!  wish + what is in view ──► which kind of work? ──► which of these things,
//!                                                     how, and is that all?
//! ```
//!
//! Of 87 invented wishes in four languages, 40 of them traps or work for a model
//! that thinks, 43 were done this way and none of them wrongly.

use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};

use super::Next;
use super::effect::Proof;
use crate::overlay::computer_control::eyes::{ControlSummary, View};
use crate::overlay::computer_control::hands::input::Button;
use crate::overlay::computer_control::hands::native::{Call, place};
use crate::overlay::computer_control::hands::{Work, files};
use crate::overlay::computer_control::judge::{Answers, Batch, Evidence, Judge};
use crate::overlay::computer_control::steps::{Action, Plan, Step, Target, described};
use crate::overlay::computer_control::trace;

const ANSWER_WITHIN: Duration = Duration::from_secs(2);
/// More than this, and the judge would read longer than the core thinks.
const MOST_THINGS: usize = 120;

/// The least sure kind of work that was right had 0.81.
const SURE_FROM: f64 = 0.8;
/// For kinds that change nothing. Right ones were as low as 0.60.
const SURE_IF_HARMLESS: f64 = 0.55;
/// What was meant had 0.84 or more, what was not 0.18 or less. One in between
/// may be either.
const MEANT_FROM: f64 = 0.8;
const NOT_MEANT_BELOW: f64 = 0.2;
/// Nothing beside it: 0.26 at most. Something beside it: 0.6 or more.
const LEFT_OVER_BELOW: f64 = 0.5;
/// A button may belong to the matter and yet do something else, such as one for
/// an answer where the user wants to read the answers. With these two, all 9 such
/// traps were left alone, and 13 of 17 right presses were made.
const NAMED_FROM: f64 = 0.25;
const ONLY_READS_BELOW: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ability {
    Mark,
    Display,
    Copy,
    Save,
    Press,
    Arrange,
}

const KINDS: [(&str, Option<Ability>); 14] = [
    (
        "Only tell the user something that is written or visible on the screen now",
        None,
    ),
    (
        "Mark, circle, highlight or point out things that are in view",
        Some(Ability::Mark),
    ),
    (
        "Put pictures or parts of the screen in front of the user as images: enlarge them, show \
         them or lay them side by side",
        Some(Ability::Display),
    ),
    (
        "Copy a picture of one thing to the clipboard",
        Some(Ability::Copy),
    ),
    ("Save pictures of things as files", Some(Ability::Save)),
    (
        "Press, open, choose or switch on a control, link, picture or tab",
        Some(Ability::Press),
    ),
    ("Write given words into a field", None),
    (
        "Arrange, resize, bring forward, minimize or close whole windows",
        Some(Ability::Arrange),
    ),
    ("Scroll or go to a place on the page", None),
    ("Play, pause or skip what is playing", None),
    ("Work with text, files or folders of the computer", None),
    (
        "Find out something about the computer itself: hardware, programs, settings, running \
         processes",
        None,
    ),
    ("Change a setting of the computer", None),
    ("Find something that is not on the screen", None),
];
const NO_KIND: &str = "Something else, several different kinds of work, or not clear";

const MARKS: [(&str, &str); 6] = [
    ("A ring or a circle", "ring"),
    ("A box or a frame", "box"),
    ("Highlighted, as with a marker", "highlight"),
    ("Underlined", "underline"),
    ("An arrow that points at it", "arrow"),
    ("Everything else goes dark", "spotlight"),
];
const USUAL_MARK: &str = "box";

/// Right for all 10 wishes it was measured with, at 0.96 or more, also when the
/// thing itself was called by its colour.
const COLOURS: [&str; 5] = ["red", "yellow", "green", "blue", "Another colour"];

const FOLDERS: [(&str, &str); 5] = [
    ("The desktop", "Desktop"),
    ("The documents", "Documents"),
    ("The downloads", "Downloads"),
    ("The pictures folder", "Pictures"),
    ("Nothing is said about where", "Pictures"),
];

/// What can happen to a window: its new state and its new place.
const CHANGES: [(&str, &str, &str); 10] = [
    ("Nothing", "", ""),
    ("To the front", "focus", ""),
    ("The left half of the screen", "focus", "left"),
    ("The right half", "focus", "right"),
    ("The upper half", "focus", "top"),
    ("The lower half", "focus", "bottom"),
    ("As large as the screen", "maximize", ""),
    ("Minimized, out of the way", "minimize", ""),
    ("Back to its normal size", "restore", ""),
    ("Closed", "close", ""),
];

impl Ability {
    fn sure_from(self) -> f64 {
        match self {
            Self::Mark | Self::Display | Self::Copy => SURE_IF_HARMLESS,
            Self::Save | Self::Press | Self::Arrange => SURE_FROM,
        }
    }

    /// What the user has when it is done.
    fn outcome(self) -> &'static str {
        match self {
            Self::Mark => "having things marked",
            Self::Display => "seeing these pictures",
            Self::Copy => "having it on the clipboard",
            Self::Save => "having these pictures as files",
            Self::Press => "having this pressed",
            Self::Arrange => "having windows arranged",
        }
    }

    /// Whether it works on this. A picture is taken only of pictures: of anything
    /// else, the user may want the words.
    fn takes(self, thing: &ControlSummary) -> bool {
        matches!(self, Self::Mark | Self::Press) || thing.kind == "picture"
    }
}

fn told(thing: &ControlSummary) -> String {
    let mut words = format!("{} {:?}", thing.kind, thing.name);
    if !thing.state.is_empty() {
        words.push_str(&format!(" ({})", thing.state));
    }
    if let Some(owner) = &thing.owner {
        words.push_str(&format!(" in {owner:?}"));
    }
    words
}

fn listed(lines: impl Iterator<Item = String>) -> String {
    let lines: Vec<String> = lines
        .enumerate()
        .map(|(at, line)| format!("{}. {line}", at + 1))
        .collect();
    lines.join("\n")
}

/// The kind of work that all of the wish comes down to.
pub(super) fn ability(judge: &Judge, asked: &str, view: &View) -> Result<Option<Ability>> {
    let screen = &view.snapshot;
    if screen.controls.len() > MOST_THINGS {
        return Ok(None);
    }
    let lines = |all: Vec<String>| all.join("\n- ");
    let words = format!(
        "The user says: {asked}\n\nOpen windows, the one in front first:\n- {}\n\nIn view in the \
         window in front:\n- {}",
        lines(screen.windows.clone()),
        lines(screen.controls.iter().map(told).collect()),
    );
    let question = "What does the user want to have done?";
    let batch = Batch::default().choice("kind", question, &KINDS.map(|(words, _)| words), NO_KIND);
    let answers = judge.decide(Evidence::default().text(&words), batch, ANSWER_WITHIN)?;
    let chosen = answers.choice("kind", KINDS.len())?;
    let ability = chosen.and_then(|(at, sure)| {
        let ability = KINDS[at].1?;
        (sure >= ability.sure_from()).then_some(ability)
    });
    trace::event!(
        "event=direct_kind kind={} ability={ability:?} conf={:.2}",
        chosen.map_or(KINDS.len(), |(at, _)| at),
        chosen.map_or(0.0, |(_, sure)| sure)
    );
    Ok(ability)
}

/// The step, if it is clear which things are meant and nothing is left over.
pub(super) fn step(
    judge: &Judge,
    asked: &str,
    view: &View,
    ability: Ability,
) -> Result<Option<Next>> {
    let screen = &view.snapshot;
    let things: Vec<&ControlSummary> = match ability {
        Ability::Arrange => Vec::new(),
        _ => screen
            .controls
            .iter()
            .filter(|thing| ability.takes(thing))
            .collect(),
    };
    let (place, list) = match ability {
        Ability::Arrange => ("Open windows", listed(screen.windows.iter().cloned())),
        _ => ("In view", listed(things.iter().map(|thing| told(thing)))),
    };
    if list.is_empty() {
        return Ok(None);
    }
    let words = format!("{place}:\n{list}\n\nThe user says: {asked}");
    let batch = questions(ability, screen.windows.len(), things.len());
    let answers = judge.decide(Evidence::default().text(&words), batch, ANSWER_WITHIN)?;
    let step = match ability {
        Ability::Arrange => arranged(&answers, &screen.windows, &screen.handles),
        _ => done_with(ability, &answers, &things, view),
    };
    trace::event!(
        "event=direct_step ability={ability:?} settled={}",
        step.is_some()
    );
    Ok(step.map(|(work, summary)| Next::Act {
        // The voice model named the task already.
        job: String::new(),
        tool: match work {
            Work::Native(_) => "native",
            _ => "do",
        },
        verify_after: !Proof::of(&work).can_end(),
        work,
        summary,
    }))
}

fn questions(ability: Ability, windows: usize, things: usize) -> Batch {
    let beside = format!(
        "Does the user want anything else beside {}?",
        ability.outcome()
    );
    let mut batch = Batch::default().noul("beside", &beside);
    if ability == Ability::Arrange {
        for at in 0..windows {
            let question = format!("What should happen to window number {}?", at + 1);
            batch = batch.choice(
                &format!("window{at}"),
                &question,
                &CHANGES.map(|(words, _, _)| words),
                "Something else, or not clear",
            );
        }
        return batch;
    }
    batch = batch.noul(
        "more",
        "Does the user also mean things that are not in this list, such as some further down, on \
         other pages or in other places?",
    );
    for at in 0..things {
        let question = format!("Does the user mean number {}?", at + 1);
        batch = batch.noul(&format!("thing{at}"), &question);
    }
    match ability {
        Ability::Mark => batch
            .choice(
                "way",
                "How does the user want it to be marked?",
                &MARKS.map(|(words, _)| words),
                "Nothing is said about how",
            )
            .choice(
                "colour",
                "Which colour does the user want the marks to have?",
                &COLOURS,
                "Nothing is said about the colour of the marks",
            ),
        Ability::Save => batch.choice(
            "way",
            "Where does the user want the files to be?",
            &FOLDERS.map(|(words, _)| words),
            "Somewhere else, or a new folder",
        ),
        Ability::Press => batch
            .noul(
                "exact",
                "Is one of these exactly what the user asks for, so that pressing it once is all \
                 there is to do?",
            )
            .noul(
                "named",
                "Do the words on one of these name the very thing that the user wants to happen?",
            )
            .noul(
                "only_reads",
                "Does the user only want to see or read something, while the one that fits best \
                 does something?",
            ),
        _ => batch,
    }
}

type Done = Option<(Work, String)>;

fn arranged(answers: &Answers, windows: &[String], handles: &[isize]) -> Done {
    if answers.noul("beside").ok()? >= LEFT_OVER_BELOW {
        return None;
    }
    let (mut calls, mut words) = (Vec::new(), Vec::new());
    for (at, (title, handle)) in windows.iter().zip(handles).enumerate() {
        let (change, sure) = answers
            .choice(&format!("window{at}"), CHANGES.len())
            .ok()??;
        if sure < SURE_FROM {
            return None;
        }
        let (told, state, part) = CHANGES[change];
        if change == 0 {
            continue;
        }
        let with = json!({ "things": [{ "Handle": handle }], "state": state, "part": part });
        calls.push(Call {
            name: "set_window",
            with,
        });
        words.push(format!("{title:?}: {}", told.to_lowercase()));
    }
    (!calls.is_empty()).then(|| {
        let summary = format!("windows {}", words.join("; "));
        (Work::Native(calls), summary)
    })
}

fn done_with(ability: Ability, answers: &Answers, things: &[&ControlSummary], view: &View) -> Done {
    if answers.noul("beside").ok()? >= LEFT_OVER_BELOW
        || answers.noul("more").ok()? >= LEFT_OVER_BELOW
    {
        return None;
    }
    let mut meant = Vec::new();
    for (at, thing) in things.iter().enumerate() {
        match answers.noul(&format!("thing{at}")).ok()? {
            likely if likely >= MEANT_FROM => meant.push(*thing),
            likely if likely > NOT_MEANT_BELOW => return None,
            _ => {}
        }
    }
    let first = *meant.first()?;
    if matches!(ability, Ability::Press | Ability::Copy) && meant.len() > 1 {
        return None;
    }
    let front = view.front.as_ref().map(|window| window.handle_raw());
    let places: Vec<Value> = meant
        .iter()
        .map(|thing| place(thing.area, &thing.name, front))
        .collect();
    let names: Vec<String> = meant
        .iter()
        .map(|thing| format!("{:?}", thing.name))
        .collect();
    let names = names.join(", ");
    let native = |name, summary: String, mut with: Value| {
        with["things"] = places.clone().into();
        Some((Work::Native(vec![Call { name, with }]), summary))
    };
    match ability {
        Ability::Mark => {
            let way = answers.choice("way", MARKS.len()).ok()?;
            let kind = way.map_or(USUAL_MARK, |(at, _)| MARKS[at].1);
            let colour = match answers.choice("colour", COLOURS.len()).ok()? {
                Some((at, _)) if at + 1 == COLOURS.len() => return None,
                colour => colour.map(|(at, _)| COLOURS[at]),
            };
            let with = json!({ "kind": kind, "color": colour });
            native("mark", format!("mark {names} with {kind}"), with)
        }
        Ability::Display => native("display", format!("show pictures {names}"), json!({})),
        Ability::Copy => native("copy_picture", format!("copy picture {names}"), json!({})),
        Ability::Save => {
            let (at, sure) = answers.choice("way", FOLDERS.len()).ok()??;
            let name = FOLDERS[at].1;
            let folder = files::folders().into_iter().find(|(it, _)| *it == name);
            let (_, folder) = folder.filter(|_| sure >= SURE_FROM)?;
            let with = json!({ "path": folder });
            native("capture", format!("save pictures {names} in {name}"), with)
        }
        Ability::Press => {
            let is_it = answers.noul("exact").ok()? >= MEANT_FROM
                && answers.noul("named").ok()? >= NAMED_FROM
                && answers.noul("only_reads").ok()? < ONLY_READS_BELOW;
            is_it.then(|| press(first))
        }
        Ability::Arrange => None,
    }
}

fn press(thing: &ControlSummary) -> (Work, String) {
    let step = Step {
        action: Action::Click {
            button: Button::Left,
            times: 1,
        },
        target: Target {
            id: Some(thing.id),
            name: Some(thing.name.clone()),
            point: Some((f64::from(thing.x), f64::from(thing.y))),
        },
        is_optional: false,
    };
    let steps = vec![step];
    let summary = described(&steps);
    (Work::Steps(Plan { app: None, steps }), summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::computer_control::eyes::Area;

    fn thing(id: u32, kind: &'static str, name: &str) -> ControlSummary {
        ControlSummary {
            id,
            name: name.to_string(),
            kind,
            state: "",
            focused: false,
            actionable: true,
            area: Area {
                left: 10,
                top: 20 * id as i32,
                width: 30,
                height: 10,
            },
            x: 5,
            y: 6,
            mark: 0,
            has_namesake: false,
            owner: None,
        }
    }

    fn answers(likely: &[f64], more: Value) -> Answers {
        let mut all = json!({ "beside": { "noul": 0.03 }, "more": { "noul": 0.05 } });
        for (at, likely) in likely.iter().enumerate() {
            all[format!("thing{at}")] = json!({ "noul": likely });
        }
        for (key, answer) in more.as_object().unwrap() {
            all[key] = answer.clone();
        }
        Answers::from_value(all)
    }

    fn chosen(at: usize, sure: f64) -> Value {
        json!({ "choice": format!("n{at:03}"), "confidence": sure })
    }

    fn done(ability: Ability, likely: &[f64], more: Value) -> Done {
        let (one, two) = (thing(1, "picture", "One"), thing(2, "picture", "Two"));
        let view = crate::overlay::computer_control::session::sample_view(0);
        done_with(ability, &answers(likely, more), &[&one, &two], &view)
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
        assert_eq!((calls.len(), calls[0].name), (1, "mark"));
        assert_eq!(calls[0].with["things"][1]["Top"], 40);
        assert!(done(Ability::Mark, &[0.95, 0.4], way.clone()).is_none());
        assert!(done(Ability::Mark, &[0.1, 0.1], way.clone()).is_none());
        let mut red = way.clone();
        red["colour"] = chosen(0, 0.99);
        let (work, _) = done(Ability::Mark, &[0.95, 0.1], red.clone()).unwrap();
        assert!(matches!(work, Work::Native(calls) if calls[0].with["color"] == "red"));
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
        assert_eq!(calls[0].with["part"], "left");
        assert_eq!(calls[1].with["things"][0]["Handle"], 9);
        assert!(arranged([chosen(0, 0.9), chosen(2, 0.6), chosen(0, 0.9)]).is_none());
        assert!(arranged([chosen(0, 0.9), chosen(0, 0.9), chosen(0, 0.9)]).is_none());
    }
}
