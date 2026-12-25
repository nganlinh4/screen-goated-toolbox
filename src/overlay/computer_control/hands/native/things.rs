//! What a call is about: a window, a control that was found before, or a place.

use std::collections::VecDeque;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::Native;
use crate::overlay::computer_control::eyes::{
    Area, Hold, Wanted, Window, Words, front, open_windows, titled,
};

/// Older ones are let go.
const MOST_HELD: usize = 20_000;

/// The controls that programs were told about, by their numbers.
#[derive(Default)]
pub(in crate::overlay::computer_control::hands) struct Things {
    held: VecDeque<Hold>,
    /// How many were let go.
    gone: u64,
}

impl Things {
    pub(super) fn keep(&mut self, hold: Hold) -> u64 {
        if self.held.len() >= MOST_HELD {
            self.held.pop_front();
            self.gone += 1;
        }
        self.held.push_back(hold);
        self.gone + self.held.len() as u64
    }

    fn get(&self, id: u64) -> Option<Hold> {
        let at = id.checked_sub(self.gone + 1)?;
        self.held.get(usize::try_from(at).ok()?).cloned()
    }
}

pub(super) enum Thing {
    Window(Window),
    Held {
        hold: Hold,
        name: String,
    },
    Place {
        area: Area,
        name: String,
        /// The window that it is in, if that is known.
        window: Option<Window>,
    },
}

impl Thing {
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Window(window) => &window.title,
            Self::Held { name, .. } | Self::Place { name, .. } => name,
        }
    }

    /// Where it is on the desktop, when it can be seen.
    pub(super) fn seen_at(&self) -> Option<Area> {
        let area = match self {
            Self::Window(window) => (!window.minimized).then_some(window.area)?,
            Self::Place { area, .. } => *area,
            Self::Held { hold, .. } => {
                let (area, in_view) = hold.place()?;
                let window = window_with(hold.window).filter(|window| !window.minimized)?;
                in_view.then_some(area.clipped_to(window.area))?
            }
        };
        (!area.is_empty()).then_some(area)
    }
}

pub(super) fn area_json(area: Area) -> Value {
    json!({ "Left": area.left, "Top": area.top, "Width": area.width, "Height": area.height })
}

pub(super) fn window_with(handle: isize) -> Option<Window> {
    let mut open = open_windows().into_iter();
    open.find(|window| window.handle_raw() == handle)
}

impl Native<'_> {
    pub(super) fn things_in(&self, with: &Value) -> Result<Vec<Thing>> {
        let given = with["things"].as_array().into_iter().flatten();
        given.map(|it| self.thing(it)).collect()
    }

    fn thing(&self, given: &Value) -> Result<Thing> {
        let name = given["Name"].as_str().unwrap_or_default().to_string();
        if let Some(id) = given["Id"].as_u64() {
            let hold = self.things.get(id);
            let hold = hold.with_context(|| format!("control {id} is not known any more"))?;
            return Ok(Thing::Held { hold, name });
        }
        // A bare number is the handle of a window, or else that of a control.
        if let Some(number) = given["Number"].as_i64()
            && window_with(number as isize).is_none()
        {
            return self.thing(&json!({ "Id": number }));
        }
        if let Some(handle) = given["Handle"].as_i64().or(given["Number"].as_i64()) {
            let window = window_with(handle as isize).context("this window is closed")?;
            return Ok(Thing::Window(window));
        }
        if let Some(area) = area_of(given) {
            let window = given["In"].as_i64();
            return Ok(Thing::Place {
                area,
                name,
                window: window.and_then(|handle| window_with(handle as isize)),
            });
        }
        if name.is_empty() {
            bail!("this takes what Get-Window, Get-Control or Get-Screen returned");
        }
        self.control_called(&name)
    }

    /// A name alone is enough when only one thing in front has it.
    fn control_called(&self, name: &str) -> Result<Thing> {
        let window = front().context("no window is in front")?;
        let wanted = Wanted::new("", name, false)?;
        let (mut found, _) = self.eyes()?.elements(&window, &wanted)?;
        if found.len() != 1 {
            bail!(
                "{} things in front are called {name:?}; choose one with Get-Control",
                found.len()
            );
        }
        let element = found.remove(0);
        Ok(Thing::Held {
            hold: element.hold,
            name: element.name,
        })
    }

    /// The windows that were given, or the one in front.
    pub(super) fn windows_in(&self, with: &Value) -> Result<Vec<Window>> {
        let given = with["windows"].as_array().map(Vec::as_slice);
        match given.unwrap_or_default() {
            [] => Ok(vec![front().context("no window is in front")?]),
            given => given.iter().map(|it| self.window_of(it)).collect(),
        }
    }

    pub(super) fn window_of(&self, given: &Value) -> Result<Window> {
        let handle = given["Handle"].as_i64().or(given["Number"].as_i64());
        let handle = handle.map(|handle| handle as isize);
        let of_control = || {
            self.things
                .get(given["Id"].as_u64()?)
                .map(|hold| hold.window)
        };
        if let Some(handle) = handle.or_else(of_control) {
            return window_with(handle).context("this window is closed");
        }
        let name = given["Name"].as_str().unwrap_or_default();
        window_called(name)
            .ok_or_else(|| anyhow!("no window is called {name:?}; take one from Get-Window"))
    }
}

/// By its title, or by its program.
fn window_called(name: &str) -> Option<Window> {
    let words = Words::new(name);
    let all = titled();
    let by_title = all.iter().find(|window| words.fit(&window.title));
    let by_program = || all.iter().find(|window| words.fit(&program_of(window)));
    let has_words = !name.trim().is_empty();
    has_words
        .then(|| by_title.or_else(by_program).cloned())
        .flatten()
}

/// The name of its program without the folder and `.exe`.
pub(super) fn program_of(window: &Window) -> String {
    let path = window.program().unwrap_or_default();
    let file = std::path::Path::new(&path).file_stem();
    file.map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn area_of(given: &Value) -> Option<Area> {
    let side = |name: &str| Some(given[name].as_f64()?.round() as i32);
    let area = Area {
        left: side("Left")?,
        top: side("Top")?,
        width: side("Width")?,
        height: side("Height")?,
    };
    (!area.is_empty()).then_some(area)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_needs_all_its_sides() {
        let given = json!({ "Left": -5, "Top": 2.6, "Width": 30, "Height": 4 });
        let area = area_of(&given).unwrap();
        assert_eq!(
            (area.left, area.top, area.width, area.height),
            (-5, 3, 30, 4)
        );
        assert_eq!(area_json(area)["Width"], 30);
        assert!(area_of(&json!({ "Left": 1, "Top": 1, "Width": 5 })).is_none());
        assert!(area_of(&json!({ "Left": 1, "Top": 1, "Width": 0, "Height": 4 })).is_none());
    }

    #[test]
    fn a_window_that_is_closed_or_unnamed_is_never_replaced_by_another() {
        assert!(window_with(1).is_none());
        assert!(window_called(" ").is_none());
        assert!(window_called("no window has a title like this 7391").is_none());
    }
}
