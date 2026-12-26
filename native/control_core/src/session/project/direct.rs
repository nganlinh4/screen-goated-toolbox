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
use crate::judge::{Answers, Batch, Evidence, Judge};
use crate::key::Button;
use crate::steps::{Action, Plan, Step, Target, described};
use crate::trace_event;
use crate::types::{Area, ControlSummary, HostCapabilities, NativeCall, View, Work};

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
pub(crate) enum Ability {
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
        "Put pictures or parts of the screen in front of the user as images: enlarge them, show them or lay them side by side",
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
    ("Work with text, files or folders of the device", None),
    (
        "Find out something about the device itself: hardware, programs, settings, running processes",
        None,
    ),
    ("Change a setting of the device", None),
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

    fn supported_by(self, caps: &HostCapabilities) -> bool {
        match self {
            Self::Press => true,
            Self::Arrange => caps.has_multi_window,
            Self::Mark | Self::Display | Self::Copy | Self::Save => caps.has_overlay,
        }
    }

    /// Whether it works on this. A picture is taken only of pictures: of anything
    /// else, the user may want the words.
    fn takes(self, thing: &ControlSummary) -> bool {
        matches!(self, Self::Mark | Self::Press) || thing.kind == "picture"
    }
}

fn place(area: Area, name: &str, window: u64) -> Value {
    json!({
        "Left": area.left,
        "Top": area.top,
        "Width": area.width,
        "Height": area.height,
        "Name": name,
        "In": window,
    })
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
    lines
        .enumerate()
        .map(|(at, line)| format!("{}. {line}", at + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The kind of work that all of the wish comes down to.
pub(crate) fn ability(
    judge: &Judge,
    asked: &str,
    view: &View,
    caps: &HostCapabilities,
) -> Result<Option<Ability>> {
    let screen = &view.snapshot;
    if screen.controls.len() > MOST_THINGS {
        return Ok(None);
    }
    let window_lines: Vec<String> = screen.windows.iter().map(|w| w.title.clone()).collect();
    let control_lines: Vec<String> = screen.controls.iter().map(told).collect();
    let words = format!(
        "The user says: {asked}\n\nOpen windows, the one in front first:\n- {}\n\nIn view in the \
         window in front:\n- {}",
        window_lines.join("\n- "),
        control_lines.join("\n- "),
    );
    let batch = Batch::default().choice(
        "kind",
        "What does the user want to have done?",
        &KINDS.map(|(w, _)| w),
        NO_KIND,
    );
    let answers = judge.decide(Evidence::default().text(&words), batch, ANSWER_WITHIN)?;
    let chosen = answers.choice("kind", KINDS.len())?;
    let picked = chosen.and_then(|(at, sure)| {
        let ab = KINDS[at].1?;
        (ab.supported_by(caps) && sure >= ab.sure_from()).then_some(ab)
    });
    trace_event!(
        "event=direct_kind kind={} ability={picked:?} conf={:.2}",
        chosen.map_or(KINDS.len(), |(at, _)| at),
        chosen.map_or(0.0, |(_, sure)| sure)
    );
    Ok(picked)
}

/// The step, if it is clear which things are meant and nothing is left over.
pub(crate) fn step(
    judge: &Judge,
    asked: &str,
    view: &View,
    caps: &HostCapabilities,
    ability: Ability,
) -> Result<Option<Next>> {
    if !ability.supported_by(caps) {
        return Ok(None);
    }
    let user_folders = &caps.user_folders;
    let screen = &view.snapshot;
    let things: Vec<&ControlSummary> = match ability {
        Ability::Arrange => Vec::new(),
        _ => screen
            .controls
            .iter()
            .filter(|thing| ability.takes(thing))
            .collect(),
    };
    let (label, list) = match ability {
        Ability::Arrange => (
            "Open windows",
            listed(screen.windows.iter().map(|w| w.title.clone())),
        ),
        _ => ("In view", listed(things.iter().map(|t| told(t)))),
    };
    if list.is_empty() {
        return Ok(None);
    }
    let words = format!("{label}:\n{list}\n\nThe user says: {asked}");
    let batch = questions(ability, screen.windows.len(), things.len());
    let answers = judge.decide(Evidence::default().text(&words), batch, ANSWER_WITHIN)?;
    let window_titles: Vec<String> = screen.windows.iter().map(|w| w.title.clone()).collect();
    let step = match ability {
        Ability::Arrange => arranged(&answers, &window_titles, &screen.handles),
        _ => done_with(ability, &answers, &things, view.front_id, user_folders),
    };
    trace_event!(
        "event=direct_step ability={ability:?} settled={}",
        step.is_some()
    );
    Ok(step.map(|(work, summary)| Next::Act {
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
            let q = format!("What should happen to window number {}?", at + 1);
            batch = batch.choice(
                &format!("window{at}"),
                &q,
                &CHANGES.map(|(w, _, _)| w),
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
        batch = batch.noul(
            &format!("thing{at}"),
            &format!("Does the user mean number {}?", at + 1),
        );
    }
    match ability {
        Ability::Mark => batch
            .choice(
                "way",
                "How does the user want it to be marked?",
                &MARKS.map(|(w, _)| w),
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
            &FOLDERS.map(|(w, _)| w),
            "Somewhere else, or a new folder",
        ),
        Ability::Press => batch
            .noul(
                "exact",
                "Is one of these exactly what the user asks for, so that pressing it once is all there is to do?",
            )
            .noul(
                "named",
                "Do the words on one of these name the very thing that the user wants to happen?",
            )
            .noul(
                "only_reads",
                "Does the user only want to see or read something, while the one that fits best does something?",
            ),
        _ => batch,
    }
}

type Done = Option<(Work, String)>;

fn arranged(answers: &Answers, windows: &[String], handles: &[u64]) -> Done {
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
        let (label, state, part) = CHANGES[change];
        if change == 0 {
            continue;
        }
        let args = json!({ "things": [{ "Handle": handle }], "state": state, "part": part });
        calls.push(NativeCall {
            name: "set_window".to_string(),
            args,
        });
        words.push(format!("{title:?}: {}", label.to_lowercase()));
    }
    (!calls.is_empty()).then(|| (Work::Native(calls), format!("windows {}", words.join("; "))))
}

fn done_with(
    ability: Ability,
    answers: &Answers,
    things: &[&ControlSummary],
    front_id: u64,
    user_folders: &[(String, String)],
) -> Done {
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
    let places: Vec<Value> = meant
        .iter()
        .map(|thing| place(thing.area, &thing.name, front_id))
        .collect();
    let names: String = meant
        .iter()
        .map(|t| format!("{:?}", t.name))
        .collect::<Vec<_>>()
        .join(", ");
    let native = |name: &str, summary: String, mut args: Value| {
        args["things"] = places.clone().into();
        Some((
            Work::Native(vec![NativeCall {
                name: name.to_string(),
                args,
            }]),
            summary,
        ))
    };
    match ability {
        Ability::Mark => {
            let kind = answers
                .choice("way", MARKS.len())
                .ok()?
                .map_or(USUAL_MARK, |(at, _)| MARKS[at].1);
            let colour = match answers.choice("colour", COLOURS.len()).ok()? {
                Some((at, _)) if at + 1 == COLOURS.len() => return None,
                colour => colour.map(|(at, _)| COLOURS[at]),
            };
            native(
                "mark",
                format!("mark {names} with {kind}"),
                json!({ "kind": kind, "color": colour }),
            )
        }
        Ability::Display => native("display", format!("show pictures {names}"), json!({})),
        Ability::Copy => native("copy_picture", format!("copy picture {names}"), json!({})),
        Ability::Save => {
            let (at, sure) = answers.choice("way", FOLDERS.len()).ok()??;
            let name = FOLDERS[at].1;
            let (_, folder) = user_folders
                .iter()
                .find(|(it, _)| it == name)
                .filter(|_| sure >= SURE_FROM)?;
            native(
                "capture",
                format!("save pictures {names} in {name}"),
                json!({ "path": folder }),
            )
        }
        Ability::Press => {
            let ok = answers.noul("exact").ok()? >= MEANT_FROM
                && answers.noul("named").ok()? >= NAMED_FROM
                && answers.noul("only_reads").ok()? < ONLY_READS_BELOW;
            ok.then(|| press(first))
        }
        Ability::Arrange => None,
    }
}

fn press(thing: &ControlSummary) -> (Work, String) {
    let steps = vec![Step {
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
    }];
    let summary = described(&steps);
    (Work::Steps(Plan { app: None, steps }), summary)
}

#[cfg(test)]
#[path = "direct_tests.rs"]
mod tests;
