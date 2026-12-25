//! Looking at windows and arranging them.

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsZoomed;

use super::things::{area_json, program_of, window_with};
use super::{Native, text};
use crate::overlay::computer_control::eyes::{Window, Words, front, titled};
use crate::overlay::computer_control::hands::window_ctl::{self, Change};

fn described(window: &Window) -> Value {
    let mut told = area_json(window.area);
    told["Handle"] = window.handle_raw().into();
    told["Title"] = window.title.as_str().into();
    told["Program"] = program_of(window).into();
    told["InFront"] = window.is_in_front().into();
    told["Minimized"] = window.minimized.into();
    let handle = HWND(window.handle_raw() as *mut _);
    told["Maximized"] = unsafe { IsZoomed(handle) }.as_bool().into();
    told
}

impl Native<'_> {
    pub(super) fn list_windows(&self, with: &Value) -> Result<Value> {
        let title = Words::new(text(with, "title"));
        let program = text(with, "program").to_lowercase();
        let program = Words::new(program.strip_suffix(".exe").unwrap_or(&program));
        let mut all = titled();
        if with["front"] == true {
            all = front().into_iter().collect();
        }
        let fitting: Vec<Value> = all
            .iter()
            .filter(|window| title.fit(&window.title) && program.fit(&program_of(window)))
            .map(described)
            .collect();
        Ok(json!({ "value": fitting }))
    }

    pub(super) fn set_windows(&self, with: &Value) -> Result<Value> {
        let state = text(with, "state");
        let change = match state {
            "" => None,
            asked => Some(Change::called(asked).ok_or_else(|| {
                anyhow!(
                    "there is no state {asked:?}; use focus, maximize, minimize, restore or close"
                )
            })?),
        };
        let side = |name: &str| with["place"][name].as_i64().map(|side| side as i32);
        let sides = ["Left", "Top", "Width", "Height"].map(side);
        let part = text(with, "part");
        let is_placed = !part.is_empty() || sides.iter().any(Option::is_some);
        if change.is_none() && !is_placed {
            bail!("give -State, -Place, or -Left, -Top, -Width and -Height");
        }
        let given = with["things"].as_array().map(Vec::as_slice);
        let given = given.unwrap_or_default();
        if given.is_empty() {
            bail!("there is no such window");
        }
        let mut after = Vec::new();
        for given in given {
            let window = self.window_of(given)?;
            let refused = |why: String| anyhow!(why);
            if let Some(change) = change {
                window_ctl::change(&window, change, self.reins).map_err(refused)?;
            }
            if is_placed {
                let [left, top, width, height] = sides;
                let mut target = match part {
                    "" => {
                        window_with(window.handle_raw()).map_or(window.area, |window| window.area)
                    }
                    part => window_ctl::part_of_screen(&window, part).map_err(refused)?,
                };
                target.left = left.unwrap_or(target.left);
                target.top = top.unwrap_or(target.top);
                target.width = width.unwrap_or(target.width);
                target.height = height.unwrap_or(target.height);
                window_ctl::place(&window, target, self.reins).map_err(refused)?;
            }
            after.push(match window_with(window.handle_raw()) {
                Some(now) => described(&now),
                None => json!({ "Title": window.title, "State": "closed" }),
            });
        }
        Ok(json!({ "value": after }))
    }
}
