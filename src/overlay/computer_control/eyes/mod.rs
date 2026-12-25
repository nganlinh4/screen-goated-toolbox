//! What the assistant sees: a picture of the monitor in use, the names of the
//! controls on it, and the open windows.
//!
//! ```text
//!  Screen::picture ──────────┐
//!  names (accessibility) ────┼──► View ──► the model
//!  words that are only drawn ─┤   (what the program does not report)
//!  open windows ─────────────┘
//!  requested target  ──► find ──► names first ──► picture position last
//! ```

mod alike;
mod annotate;
mod cached;
mod capture;
mod drawn;
mod elements;
mod find;
mod focus;
mod matching;
mod names;
mod page;
mod pictures;
mod rights;
mod settle;
mod shots;
mod shown;
mod tabs;
mod tick;
mod tie;
mod windows;
mod written;

use ::windows::Win32::Foundation::HWND;
use anyhow::Result;

pub(super) use alike::{Again, One, Which};
pub(super) use capture::{Area, FineLook, Screen};
pub(super) use elements::{Hold, Use, Wanted, Words};
pub(super) use find::{Finding, Spot};
pub(super) use focus::Focus;
pub(super) use matching::{is_titled_prefix, likeness, plain};
pub(super) use names::Control;
pub(super) use page::{ControlSummary, PageText, Passage, Snapshot, is_same_name, text_in_front};
pub(super) use pictures::Pixels;
pub(super) use settle::{
    Patience, attended, changed, changed_around, changed_share, wait_for_rest,
};
pub(super) use shots::Portrait;
pub(super) use tabs::{Tab, strip_tab_status};
pub(super) use tick::{Tick, scale_at};
pub(super) use tie::{Place, Tie};
pub(super) use windows::{Window, at as window_at, front, open as open_windows, titled};

use super::hands::playback;
use super::trace;
use page::{drop_occluded_duplicate_fields, notes};

/// Every window has a title, a menu and buttons to close it.
const WINDOW_BUTTONS: usize = 6;
/// A message takes up less than a third of the screen.
const MESSAGE_SHARE: i64 = 3;
const MOST_MESSAGE_TEXTS: usize = 8;
const MOST_MESSAGE_CHARS: usize = 300;

/// Owns one thread's access to the names on the screen.
pub(super) struct Eyes {
    reader: names::Reader,
}

/// One look at the screen, ready to be sent.
#[derive(Clone, Debug)]
pub(super) struct View {
    /// The monitor its coordinates belong to.
    pub screen: Screen,
    /// The window in front when it was taken.
    pub front: Option<Window>,
    pub jpeg: Vec<u8>,
    pub notes: String,
    /// Tiny copy of the picture, to skip sending the same screen twice.
    pub glance: Vec<u8>,
    /// Untruncated structured desktop inventory for Decision 2 direct routing.
    pub snapshot: Snapshot,
}

/// A message box.
#[derive(Debug, PartialEq)]
pub(super) struct Alert {
    pub text: String,
    buttons: Vec<String>,
}

impl Alert {
    pub(super) fn has(&self, name: &str) -> bool {
        let name = plain(name);
        let all = self.buttons.iter().chain([&self.text]);
        all.into_iter()
            .any(|text| likeness(&name, &plain(text)) > 0.0)
    }
}

fn said_in(controls: &[Control]) -> Option<String> {
    let said: Vec<&str> = controls
        .iter()
        .filter(|control| control.kind == "text" && !control.name.trim().is_empty())
        .take(MOST_MESSAGE_TEXTS)
        .map(|control| control.name.as_str())
        .collect();
    let said: String = said.join(" ").chars().take(MOST_MESSAGE_CHARS).collect();
    (!said.is_empty()).then_some(said)
}

/// Where something can be written or chosen, it is a dialog to work in.
fn alert_in(controls: &[Control]) -> Option<Alert> {
    let is_plain = |control: &Control| {
        matches!(
            control.kind,
            "" | "text" | "button" | "checkbox" | "link" | "item"
        )
    };
    let buttons: Vec<String> = controls
        .iter()
        .filter(|control| control.kind == "button")
        .map(|control| control.name.clone())
        .collect();
    let is_alert = !buttons.is_empty() && controls.iter().all(is_plain);
    is_alert.then_some(Alert {
        text: said_in(controls)?,
        buttons,
    })
}

impl Eyes {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            reader: names::Reader::new()?,
        })
    }

    /// Look at `screen`: clean picture, indexed control names, windows.
    pub(super) fn look(&self, screen: Screen) -> Result<View> {
        self.look_marked(screen, None)
    }

    /// Look at `screen`, optionally stamping a red calibration crosshair at
    /// `pointer_px` onto the returned JPEG before WIC encoding.
    pub(super) fn look_marked(
        &self,
        screen: Screen,
        pointer_px: Option<(i32, i32)>,
    ) -> Result<View> {
        let front = front();
        // The names need this thread, the pixels do not.
        let (controls, jpeg, glance, media) = std::thread::scope(|scope| {
            let jpeg = scope.spawn(move || screen.picture_marked(pointer_px));
            let glance = scope.spawn(|| screen.glance());
            let media = scope.spawn(playback::summary);
            let drawn = scope.spawn(trace::carried(move || drawn::words(screen)));
            let mut controls = self.reported(screen, names::Reader::grouped_controls);
            let drawn = drawn.join().unwrap_or_default();
            controls.append(&mut drawn::unexplained(drawn, &controls));
            (controls, jpeg.join(), glance.join(), media.join())
        });
        let failed = |_| anyhow::anyhow!("copying the screen failed");
        let url = self.front_url();
        let open = titled();
        let mut snapshot = page::snapshot(screen, &controls, &open, url.clone());
        snapshot.cursor = screen.cursor_model();
        snapshot.media = media.unwrap_or_default();
        let mut text = notes(screen, &controls, &open, url.as_deref(), &snapshot);
        if let Some(px) = pointer_px
            && screen.area.contains(px)
        {
            let (mx, my) = screen.to_model(px);
            text.push_str(&format!(
                "\nLast pointer landed at {mx},{my} (marked with red crosshair)."
            ));
        }
        Ok(View {
            screen,
            front,
            jpeg: jpeg.map_err(failed)??,
            glance: glance.map_err(failed)??,
            notes: text,
            snapshot,
        })
    }

    /// Controls of the app in front that lie on `screen`. Games and 3D programs
    /// name none of theirs, so there it is what can be read.
    fn controls(&self, screen: Screen) -> Vec<Control> {
        self.controls_read_by(screen, names::Reader::controls)
    }

    fn controls_read_by(
        &self,
        screen: Screen,
        read: fn(&names::Reader, HWND) -> Result<Vec<Control>>,
    ) -> Vec<Control> {
        let mut found = self.reported(screen, read);
        for window in windows::front_group() {
            let is_inside = |control: &&Control| window.area.contains(control.area.center());
            if found.iter().filter(is_inside).count() <= WINDOW_BUTTONS {
                add_written(&mut found, written_in(&window));
            }
        }
        found.retain_mut(|control| {
            control.area = control.area.clipped_to(screen.area);
            !control.area.is_empty()
        });
        found
    }

    /// How long each source of a look takes on its own.
    #[cfg(test)]
    pub(super) fn sources(&self, screen: Screen) -> Vec<(&'static str, f64)> {
        let timed = |name, action: &dyn Fn()| {
            let started = std::time::Instant::now();
            action();
            (name, started.elapsed().as_secs_f64() * 1000.0)
        };
        let main = windows::front_group();
        vec![
            timed("controls", &|| {
                drop(self.reported(screen, names::Reader::grouped_controls));
            }),
            timed("places of text", &|| {
                main.iter()
                    .for_each(|it| drop(self.reader.text_places(it.handle())));
            }),
            timed("recognition", &|| drop(written::labels_in(screen.area))),
            timed("page text", &|| drop(self.page_text())),
            timed("drawn words", &|| drop(drawn::words(screen))),
        ]
    }

    /// What the app in front says that it shows on `screen`.
    fn reported(
        &self,
        screen: Screen,
        read: fn(&names::Reader, HWND) -> Result<Vec<Control>>,
    ) -> Vec<Control> {
        let mut found: Vec<Control> = windows::front_group()
            .iter()
            .flat_map(|window| {
                read(&self.reader, window.handle()).unwrap_or_else(|error| {
                    crate::log_info!("[Control] names unavailable: {error:#}");
                    Vec::new()
                })
            })
            .filter_map(|control| on_screen(control, screen))
            .collect();
        drop_occluded_duplicate_fields(&mut found, |control| {
            self.reader.at(control.area.center()).is_some_and(|hit| {
                hit.kind == control.kind
                    || hit.area == control.area
                    || (!hit.name.is_empty()
                        && plain(&hit.name) == plain(&control.name)
                        && control.area.contains(hit.area.center()))
            })
        });
        found
    }

    /// A window that only tells or asks something.
    pub(super) fn alert(&self, screen: Screen) -> Option<Alert> {
        alert_in(&self.small_window(screen)?)
    }

    fn small_window(&self, screen: Screen) -> Option<Vec<Control>> {
        let window = windows::front()?;
        let size = |area: Area| i64::from(area.width) * i64::from(area.height);
        let is_small = size(window.area) * MESSAGE_SHARE <= size(screen.area);
        is_small
            .then(|| self.reader.controls(window.handle()).ok())
            .flatten()
    }

    /// Hold on to what is at a point, to follow it when it moves.
    pub(super) fn tie(&self, point: (i32, i32)) -> Option<Tie> {
        Tie::new(self.reader.live_at(point), point)
    }

    /// What lies under a point the model could only see, not name.
    pub(super) fn at(&self, point: (i32, i32)) -> Option<Control> {
        self.reader.at(point)
    }

    #[cfg(test)]
    pub(super) fn everything_in_front(&self) -> Vec<String> {
        let windows = windows::front_group();
        let lines = |window: &Window| {
            let mut lines = vec![format!("WINDOW {:?} {:?}", window.title, window.area)];
            lines.extend(self.reader.everything(window.handle()));
            let written = written_in(window);
            lines.extend(
                written
                    .iter()
                    .map(|it| format!("drawn {:?} {:?}", it.name, it.area)),
            );
            lines
        };
        windows.iter().flat_map(lines).collect()
    }

    /// Where the menu or list lies that the app in front has open.
    pub(super) fn open_list(&self) -> Option<Area> {
        let mut popups = windows::front_group();
        popups.pop();
        popups
            .into_iter()
            .find(Window::is_menu)
            .map(|menu| menu.area)
    }

    /// What was found there, when it can say whether it is on.
    pub(super) fn tick(&self, spot: &Spot) -> Option<Tick> {
        windows::front_group()
            .iter()
            .find_map(|window| self.reader.tick(window.handle(), spot))
    }

    pub(super) fn focused(&self) -> Option<Focus> {
        self.reader.focused()
    }
}

fn written_in(window: &Window) -> Vec<Control> {
    written::labels(window).unwrap_or_else(|error| {
        crate::log_info!("[Control] could not read the window: {error:#}");
        Vec::new()
    })
}

/// Text on a control is its name already.
fn add_written(controls: &mut Vec<Control>, mut labels: Vec<Control>) {
    labels.retain(|label| {
        !controls.iter().any(|control| {
            !control.kind.is_empty()
                && control.kind != "page"
                && control.area.contains(label.area.center())
        })
    });
    controls.append(&mut labels);
}

fn on_screen(mut control: Control, screen: Screen) -> Option<Control> {
    control.area = control.area.clipped_to(screen.area);
    (!control.area.is_empty()).then_some(control)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Screen = Screen {
        area: Area {
            left: 0,
            top: 0,
            width: 1000,
            height: 1000,
        },
        number: 2,
        count: 2,
    };

    #[test]
    fn what_is_written_on_a_control_is_not_listed_twice() {
        let mut controls = vec![control("OK", "button", 1, 100), control("", "", 9, 300)];
        let written = |name, x| control(name, written::KIND, 100, x);
        add_written(
            &mut controls,
            vec![written("OK", 102), written("Scripting", 300)],
        );
        let names: Vec<&str> = controls.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["OK", "", "Scripting"]);
    }

    fn control(name: &str, kind: &'static str, rank: usize, x: i32) -> Control {
        Control {
            name: name.to_string(),
            kind,
            rank,
            area: Area {
                left: x,
                top: 20,
                width: 20,
                height: 20,
            },
            enabled: true,
            ..Control::default()
        }
    }

    #[test]
    fn notes_group_controls_and_say_what_is_on_or_off() {
        let mut wifi = control("Wi-Fi", "checkbox", 4, 100);
        wifi.state = "on";
        let mut save = control("Save", "button", 2, 200);
        save.enabled = false;
        let controls = [wifi, save, control("Open", "button", 2, 300)];
        let mut snap = page::snapshot(
            SCREEN,
            &controls,
            &[],
            Some("https://example.com/app".to_string()),
        );
        snap.media = Some("\"Player\" is paused".to_string());
        let text = notes(
            SCREEN,
            &controls,
            &[],
            Some("https://example.com/app"),
            &snap,
        );
        assert_eq!(
            text,
            "Screen 2 of 2: 1000x1000 px (0..1000 coords).\nURL: https://example.com/app\nMedia, as reported by Windows: \"Player\" is paused\nbutton: \"Save\" 210,30 disabled; #1 \"Open\" 310,30\ncheckbox: #2 \"Wi-Fi\" 110,30 on\n"
        );
    }

    #[test]
    fn a_page_full_of_links_stays_short() {
        let links: Vec<Control> = (0..500)
            .map(|index| control(&format!("Link {index}"), "link", 15, index))
            .collect();
        let snap = page::snapshot(SCREEN, &links, &[], None);
        let text = notes(SCREEN, &links, &[], None, &snap);
        assert_eq!(text.matches("\"Link ").count(), 40);
        assert!(text.contains("More controls"));
    }

    #[test]
    fn a_message_box_is_no_dialog_to_work_in() {
        let mut box_ = vec![
            control("Replace the file?", "text", 1, 10),
            control("Yes", "button", 2, 100),
        ];
        let alert = alert_in(&box_).unwrap();
        assert!(alert.has("Yes") && alert.has("replace the file"));
        assert!(!alert.has("File name"));
        box_.push(control("File name", "text field", 0, 200));
        assert_eq!(alert_in(&box_), None);
        assert_eq!(said_in(&box_).as_deref(), Some("Replace the file?"));
    }
}
