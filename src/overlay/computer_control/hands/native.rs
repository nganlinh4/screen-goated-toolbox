//! What the app does for a program that calls it, and for the judge when it is
//! sure what is meant: windows, controls without the mouse, sharp pictures, and
//! things on the screen of the user.
//!
//! ```text
//!  program (kit.ps1) ──► call ──► things: what is it about? ──► windows, use,
//!  judge ──────────────┘                                        shots, stage, input
//! ```

mod shots;
mod things;
mod windows;

use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::input::{self, Button};
use super::keys::parse_key_sequence;
use super::reins::Reins;
use super::work::motion::{AtWork, within_reach};
use super::{Picture, Trouble};
use crate::overlay::computer_control::eyes::{Area, Eyes, Screen, Use, Wanted, front};
use crate::overlay::computer_control::{stage, trace};
use crate::overlay::utils::clipboard::lend_clipboard;
pub(super) use things::Things;
use things::{Thing, area_json};

/// How long a program takes to notice what was done to it.
const IT_REACTS: Duration = Duration::from_millis(120);
const PASTING_TAKES: Duration = Duration::from_millis(600);
const MOST_PAGE_CHARS: usize = 400_000;

/// One function with what it is given.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct Call {
    pub name: &'static str,
    pub with: Value,
}

/// Something in view by its place, for the things of a call.
pub(in crate::overlay::computer_control) fn place(
    area: Area,
    name: &str,
    window: Option<isize>,
) -> Value {
    let mut place = area_json(area);
    place["Name"] = name.into();
    place["In"] = window.into();
    place
}

/// The functions, for as long as one program runs.
pub(super) struct Native<'a> {
    pub eyes: Option<&'a Eyes>,
    pub reins: &'a Reins,
    pub things: &'a mut Things,
    /// What the brain gets to see with the report.
    pub pictures: Vec<Picture>,
}

impl Native<'_> {
    /// The reply to a call: `value`, and `warning` when there is one.
    pub(super) fn call(&mut self, name: &str, with: &Value) -> Result<Value, String> {
        let started = Instant::now();
        let reply = self.carry_out(name, with);
        trace::event!(
            "event=native_call name={} ok={} duration_ms={}",
            known(name),
            reply.is_ok(),
            started.elapsed().as_millis()
        );
        reply.map_err(|error| format!("{error:#}"))
    }

    fn carry_out(&mut self, name: &str, with: &Value) -> Result<Value> {
        self.reins.check().map_err(Trouble::from).map_err(told)?;
        match name {
            "windows" => self.list_windows(with),
            "screens" => screens(with),
            "set_window" => self.set_windows(with),
            "controls" => self.controls(with),
            "use_control" => self.use_controls(with),
            "page_text" => self.page_text(with),
            "capture" => self.capture(with),
            "copy_picture" => self.copy_picture(with),
            "show_pictures" => self.show_pictures(with),
            "display" => self.display(with),
            "view" => self.view(with),
            "mark" => self.mark(with),
            "note" => value(stage::note(text(with, "text"))),
            "keys" => self.keys(with),
            "pointer" => self.pointer(with),
            other => bail!("the app has no function {other:?}"),
        }
    }

    fn eyes(&self) -> Result<&Eyes> {
        self.eyes.context("the screen cannot be read at the moment")
    }

    fn controls(&mut self, with: &Value) -> Result<Value> {
        let in_view = with["in_view"] == true;
        let wanted = Wanted::new(text(with, "kind"), text(with, "name"), in_view)?;
        let (mut all, mut are_more) = (Vec::new(), false);
        for window in self.windows_in(with)? {
            let (found, more) = self.eyes()?.elements(&window, &wanted)?;
            are_more |= more;
            for element in found {
                let mut told = area_json(element.area);
                told["Name"] = element.name.into();
                told["Kind"] = element.kind.into();
                told["Value"] = element.value.into();
                told["State"] = element.state.into();
                told["InView"] = element.in_view.into();
                told["Window"] = window.title.as_str().into();
                told["Id"] = self.things.keep(element.hold).into();
                all.push(told);
            }
        }
        let warning = are_more.then(|| {
            format!(
                "Only the first {} are listed; ask for a kind or a name.",
                all.len()
            )
        });
        Ok(json!({ "value": all, "warning": warning }))
    }

    fn use_controls(&mut self, with: &Value) -> Result<Value> {
        let words = with["text"].as_str();
        let action = text(with, "action");
        let how = match (action, words) {
            ("", Some(_)) => None,
            ("", None) => Some(Use::Press),
            (asked, _) => Some(Use::called(asked).with_context(|| {
                format!(
                    "there is no action {asked:?}; use press, select, toggle, expand, collapse, \
                     reveal or focus, or give -Text"
                )
            })?),
        };
        let mut after = Vec::new();
        for thing in self.things_in(with)? {
            self.reins.check().map_err(Trouble::from).map_err(told)?;
            let Thing::Held { hold, name } = thing else {
                bail!("this takes what Get-Control returned");
            };
            if let Some(how) = how {
                hold.put_to_use(how).with_context(|| format!("{name:?}"))?;
            }
            if let Some(words) = words {
                hold.write(words).with_context(|| format!("{name:?}"))?;
            }
            self.pause(IT_REACTS)?;
            after.push(match (hold.place(), hold.now()) {
                (Some((area, in_view)), Some((state, value))) => {
                    let mut now = area_json(area);
                    now["Name"] = name.into();
                    now["State"] = state.into();
                    now["Value"] = value.into();
                    now["InView"] = in_view.into();
                    now["Id"] = self.things.keep(hold).into();
                    now
                }
                _ => json!({ "Name": name, "State": "gone from the screen" }),
            });
        }
        if after.is_empty() {
            bail!("no control was given");
        }
        value(Ok(after.into()))
    }

    fn page_text(&self, with: &Value) -> Result<Value> {
        let mut all = Vec::new();
        for window in self.windows_in(with)? {
            all.push(self.eyes()?.text_of_window(&window)?);
        }
        let all = all.join("\n\n");
        let cut = all.char_indices().nth(MOST_PAGE_CHARS).map(|(at, _)| at);
        Ok(json!({
            "value": &all[..cut.unwrap_or(all.len())],
            "warning": cut.map(|_| format!("Only the first {MOST_PAGE_CHARS} characters.")),
        }))
    }

    fn mark(&mut self, with: &Value) -> Result<Value> {
        let given = self.things_in(with)?;
        if given.is_empty() {
            bail!("nothing was given to mark");
        }
        let count = given.len();
        let mut in_view = Vec::new();
        for thing in given {
            if let Some(area) = thing.seen_at() {
                in_view.push((area, thing.name().to_string()));
            }
        }
        let hidden = count - in_view.len();
        if in_view.is_empty() {
            bail!("none of these {count} is in view, so nothing was marked");
        }
        let look = json!({
            "kind": text(with, "kind"), "text": text(with, "text"), "color": text(with, "color"),
        });
        let marked = stage::mark_things(in_view, &look).map_err(|why| anyhow!(why))?;
        let warning =
            (hidden > 0).then(|| format!("{hidden} more are out of view and not marked."));
        Ok(json!({ "value": format!("Marked {marked} of {count}."), "warning": warning }))
    }

    fn keys(&self, with: &Value) -> Result<Value> {
        let (keys, words) = (text(with, "keys"), text(with, "text"));
        let chords = match keys {
            "" => Vec::new(),
            // As other programs write them.
            keys => parse_key_sequence(&keys.replace(['{', '}'], "").to_lowercase())?,
        };
        if chords.is_empty() && words.is_empty() {
            bail!("give -Keys or -Text");
        }
        let _at_work = AtWork::begin();
        within_reach().map_err(told)?;
        if !words.is_empty() {
            self.type_in(words)?;
        }
        input::press_chords(&chords, self.reins).map_err(told)?;
        self.pause(IT_REACTS)?;
        let target = front().map(|window| window.title).unwrap_or_default();
        value(Ok(format!("Sent to {target:?}.").into()))
    }

    fn type_in(&self, words: &str) -> Result<()> {
        let focused = self.eyes.and_then(Eyes::focused);
        if focused.is_some_and(|focus| focus.control.password) {
            bail!("this is a password field; the user has to fill it in");
        }
        if !input::is_better_pasted(words) {
            return input::type_text(words, self.reins).map_err(told);
        }
        let kept = lend_clipboard(words)?;
        let done = input::press_chords(&parse_key_sequence("ctrl+v")?, self.reins)
            .map_err(told)
            .and_then(|()| self.pause(PASTING_TAKES));
        kept.give_back()?;
        done
    }

    fn pointer(&self, with: &Value) -> Result<Value> {
        let side = |name: &str| with[name].as_i64().unwrap_or_default() as i32;
        let point = (side("x"), side("y"));
        if !Screen::all().iter().any(|it| it.area.contains(point)) {
            bail!("{},{} is on no screen", point.0, point.1);
        }
        let press = match text(with, "action") {
            "" | "click" | "left" => Some((Button::Left, 1)),
            "double" | "doubleclick" => Some((Button::Left, 2)),
            "right" | "rightclick" => Some((Button::Right, 1)),
            "middle" => Some((Button::Middle, 1)),
            "move" | "hover" => None,
            other => {
                bail!("there is no action {other:?}; use click, double, right, middle or move")
            }
        };
        let _at_work = AtWork::begin();
        within_reach().map_err(told)?;
        input::glide_to(point, self.reins).map_err(told)?;
        if let Some((button, times)) = press {
            input::click(button, times, self.reins).map_err(told)?;
        }
        self.pause(IT_REACTS)?;
        let target = front().map(|window| window.title).unwrap_or_default();
        value(Ok(format!("{target:?} is in front now.").into()))
    }

    fn pause(&self, time: Duration) -> Result<()> {
        self.reins
            .pause(time)
            .map_err(|why| told(Trouble::from(why)))
    }
}

fn screens(with: &Value) -> Result<Value> {
    let in_use = Screen::in_use()?;
    let screen = match with["number"].as_u64().unwrap_or(0) {
        0 => in_use,
        number => Screen::all()
            .into_iter()
            .find(|screen| screen.number as u64 == number)
            .with_context(|| format!("there is no screen {number}"))?,
    };
    let mut told = area_json(screen.area);
    let work = screen.work_area();
    for (name, side) in [
        ("WorkLeft", work.left),
        ("WorkTop", work.top),
        ("WorkWidth", work.width),
        ("WorkHeight", work.height),
    ] {
        told[name] = side.into();
    }
    told["Number"] = screen.number.into();
    told["Count"] = screen.count.into();
    told["InUse"] = (screen == in_use).into();
    value(Ok(told))
}

fn value(done: Result<Value>) -> Result<Value> {
    done.map(|value| json!({ "value": value }))
}

fn text<'a>(with: &'a Value, field: &str) -> &'a str {
    with[field].as_str().map(str::trim).unwrap_or_default()
}

fn told(trouble: Trouble) -> anyhow::Error {
    match trouble {
        Trouble::Stopped(why) => anyhow!("stopped: {}", why.reason()),
        Trouble::Problem(_, what) => anyhow!(what),
    }
}

/// Only names that are ours belong into the log.
fn known(name: &str) -> &str {
    const NAMES: [&str; 15] = [
        "windows",
        "screens",
        "set_window",
        "controls",
        "use_control",
        "page_text",
        "capture",
        "copy_picture",
        "show_pictures",
        "display",
        "view",
        "mark",
        "note",
        "keys",
        "pointer",
    ];
    NAMES.into_iter().find(|it| *it == name).unwrap_or("other")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, with: Value) -> Result<Value, String> {
        let (reins, mut things) = (Reins::default(), Things::default());
        let mut native = Native {
            eyes: None,
            reins: &reins,
            things: &mut things,
            pictures: Vec::new(),
        };
        native.call(name, &with)
    }

    #[test]
    fn a_wrong_call_says_what_is_possible_and_does_nothing() {
        assert!(call("dance", json!({})).unwrap_err().contains("dance"));
        let kind = call("controls", json!({ "kind": "banana" })).unwrap_err();
        assert!(kind.contains("picture"), "{kind}");
        let action = json!({ "action": "polish", "things": [] });
        assert!(call("use_control", action).unwrap_err().contains("reveal"));
        assert!(call("keys", json!({})).unwrap_err().contains("-Text"));
        let nowhere = json!({ "x": -99_999, "y": 0 });
        assert!(call("pointer", nowhere).unwrap_err().contains("no screen"));
        assert!(call("mark", json!({ "things": [] })).is_err());
    }

    #[test]
    fn a_screen_has_its_place_and_the_part_without_the_taskbar() {
        let screen = &call("screens", json!({})).unwrap()["value"];
        assert!(screen["Width"].as_i64() >= screen["WorkWidth"].as_i64());
        assert!(screen["WorkHeight"].as_i64() > Some(0));
        assert_eq!(screen["InUse"], true);
        assert!(call("screens", json!({ "number": 99 })).is_err());
    }
}
