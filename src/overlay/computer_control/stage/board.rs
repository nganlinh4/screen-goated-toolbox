//! All that is on the page now. The page cannot keep it: it may still be
//! loading, or be a new one after its process died.
//!
//! Each change is noted and sent to the page under one lock, so a new page that
//! is told all of it misses nothing and is told nothing twice.

use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};

use super::commands::Command;
use super::run;
use crate::win_raii::lock_unpoisoned;
use sgt_control_core::stage_shared::{
    Entry, Inventory, SketchPicture as Picture, TIMER, script_json,
};

struct Board {
    items: Inventory,
    /// Where the screen is calm.
    map: Value,
    /// What was last said about each part around the orb, as a script.
    controls: String,
    command: Option<Command>,
    job: String,
    watching: String,
    words: String,
}

static BOARD: Mutex<Board> = Mutex::new(Board::EMPTY);

impl Board {
    const EMPTY: Self = Self {
        items: Inventory::new(),
        map: Value::Null,
        controls: String::new(),
        command: None,
        job: String::new(),
        watching: String::new(),
        words: String::new(),
    };

    /// Everything, for a page that shows nothing yet.
    fn replay(&mut self, now: Instant) -> String {
        self.items.prune(now);
        let mut script = String::from("Stage.clear();");
        script.push_str(&Command::script(self.command.as_ref()));
        for part in [&self.controls, &self.job, &self.watching, &self.words] {
            script.push_str(part);
        }
        for entry in self.items.entries() {
            let spec = entry.spec_at(now);
            script.push_str(&show_script(&[spec], &[], &entry.screen, &self.map));
            if let Some(moved) = &entry.moved {
                script.push_str(&format!("Stage.follow([{}]);", script_json(moved)));
            }
            if let Some(picture) = &entry.picture {
                script.push_str(&paint_script(&entry.id, picture.run, &picture.tags));
                if picture.is_finished {
                    script.push_str(&call("painted", &entry.id));
                }
            }
        }
        script
    }
}

fn show_script(items: &[Value], clear: &[String], screen: &Value, map: &Value) -> String {
    let message = json!({ "items": items, "clear": clear, "screen": screen, "map": map });
    format!("Stage.show({});", script_json(&message))
}

fn paint_script(id: &str, run: u64, tags: &str) -> String {
    let (id, tags) = (script_json(&id.into()), script_json(&tags.into()));
    format!("Stage.paint({id},{run},{tags});")
}

fn call(name: &str, id: &str) -> String {
    format!("Stage.{name}({});", script_json(&id.into()))
}

/// A page has loaded: bring it up to date.
pub(in crate::overlay::computer_control) fn replay() {
    let mut board = lock_unpoisoned(&BOARD);
    run(&board.replay(Instant::now()));
}

/// Draw `entries` after removing what `clear` names.
pub(super) fn show(entries: Vec<Entry>, clear: &[String], screen: &Value, map: Option<Value>) {
    let specs: Vec<Value> = entries.iter().map(|entry| entry.spec.clone()).collect();
    let mut board = lock_unpoisoned(&BOARD);
    clear.iter().for_each(|id| board.items.remove(id));
    entries
        .into_iter()
        .for_each(|entry| board.items.record(entry));
    if let Some(map) = map {
        board.map = map;
    }
    run(&show_script(&specs, clear, screen, &board.map));
}

/// Draw something too short-lived to be worth remembering.
pub(super) fn flash(spec: Value, screen: &Value) {
    run(&show_script(&[spec], &[], screen, &Value::Null));
}

/// What the items are tied to moved, or went out of sight.
pub(super) fn follow(moves: Vec<Value>) {
    let mut board = lock_unpoisoned(&BOARD);
    for moved in &moves {
        if let Some(entry) = moved["id"].as_str().and_then(|id| board.items.get(id)) {
            entry.moved = Some(moved.clone());
        }
    }
    run(&format!("Stage.follow({});", script_json(&moves.into())));
}

pub(super) fn shows(id: &str) -> bool {
    lock_unpoisoned(&BOARD).items.get(id).is_some()
}

pub(super) fn is_timer(id: &str) -> bool {
    let mut board = lock_unpoisoned(&BOARD);
    board.items.get(id).is_some_and(|entry| entry.kind == TIMER)
}

/// The page removed the item by itself.
pub(super) fn forget(id: &str) {
    lock_unpoisoned(&BOARD).items.remove(id);
}

pub(super) fn remove(id: &str) {
    let mut board = lock_unpoisoned(&BOARD);
    board.items.remove(id);
    run(&call("remove", id));
}

pub(super) fn clear() {
    let mut board = lock_unpoisoned(&BOARD);
    board.items.remove("*");
    run("Stage.clear();");
}

/// Everything but the timers leaves.
pub(super) fn clear_marks() {
    let mut board = lock_unpoisoned(&BOARD);
    board.items.clear_marks();
    run("Stage.clearMarks();");
}

pub(super) fn summary() -> Option<String> {
    lock_unpoisoned(&BOARD).items.summary_at(Instant::now())
}

// ---- sketches ----

/// More of the picture `id`; another `run_id` starts it from the beginning.
pub(super) fn paint(id: &str, run_id: u64, tags: &str) {
    let mut board = lock_unpoisoned(&BOARD);
    let Some(entry) = board.items.get(id) else {
        return;
    };
    match &mut entry.picture {
        Some(picture) if picture.run == run_id => picture.tags.push_str(tags),
        picture => {
            *picture = Some(Picture {
                run: run_id,
                tags: tags.to_string(),
                is_finished: false,
            });
        }
    }
    run(&paint_script(id, run_id, tags));
}

pub(super) fn painted(id: &str) {
    let mut board = lock_unpoisoned(&BOARD);
    if let Some(picture) = board.items.get(id).and_then(|entry| entry.picture.as_mut()) {
        picture.is_finished = true;
        run(&call("painted", id));
    }
}

/// The finished picture under this id, to change it.
pub(super) fn picture(id: &str) -> Option<String> {
    let mut board = lock_unpoisoned(&BOARD);
    let picture = board.items.get(id)?.picture.as_ref()?;
    picture.is_finished.then(|| picture.tags.clone())
}

// ---- around the orb ----

pub(in crate::overlay::computer_control) fn text_only(enabled: bool, gui_only: bool) {
    let mut board = lock_unpoisoned(&BOARD);
    board.command = enabled.then(|| Command::new(gui_only));
    run(&Command::script(board.command.as_ref()));
}

pub(in crate::overlay::computer_control) fn begin_command() -> Option<u64> {
    let mut board = lock_unpoisoned(&BOARD);
    let command = board.command.as_mut()?;
    let id = command.begin();
    run(&Command::script(Some(command)));
    Some(id)
}

pub(in crate::overlay::computer_control) fn finish_command(id: u64, status: &str, summary: &str) {
    let mut board = lock_unpoisoned(&BOARD);
    if let Some(command) = &mut board.command
        && command.finish(id, status, summary)
    {
        run(&Command::script(Some(command)));
    }
}

pub(in crate::overlay::computer_control) fn end_commands(failed: bool) {
    let mut board = lock_unpoisoned(&BOARD);
    if let Some(mut command) = board.command.take()
        && command.end(failed)
    {
        run(&Command::script(Some(&command)));
    }
}

pub(super) fn set_controls(script: String) {
    set(|board| &mut board.controls, script);
}

pub(super) fn set_job(script: String) {
    set(|board| &mut board.job, script);
}

pub(super) fn set_watching(script: String) {
    set(|board| &mut board.watching, script);
}

pub(super) fn set_words(script: String) {
    set(|board| &mut board.words, script);
}

pub(super) fn hush(milliseconds: u32) {
    let mut board = lock_unpoisoned(&BOARD);
    board.words.clear();
    run(&format!("Stage.hush({milliseconds});"));
}

fn set(part: fn(&mut Board) -> &mut String, script: String) {
    let mut board = lock_unpoisoned(&BOARD);
    run(&script);
    *part(&mut board) = script;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn command_status_survives_caption_and_job_changes_and_replay() {
        let mut board = Board::EMPTY;
        assert!(board.replay(Instant::now()).contains("Stage.command(null)"));
        let command = board.command.insert(Command::default());
        let id = command.begin();
        let running = board.replay(Instant::now());
        assert!(running.contains(r#""state":"running""#));
        assert!(board.command.as_mut().unwrap().finish(id, "done", "result"));
        board.job = "Stage.job(null);".into();
        board.words.clear();
        let replay = board.replay(Instant::now());
        assert!(replay.contains(r#""state":"done""#));
        assert!(replay.contains(r#""id":1"#));
        assert!(replay.contains(r#""detail":"result""#));
        assert!(!replay.contains("running"));
    }

    #[test]
    fn a_new_page_gets_all_that_the_old_one_showed() {
        let now = Instant::now();
        let mut board = Board::EMPTY;
        board.job = "Stage.job(\"Work\");".into();
        board.items.record(Entry {
            id: "over".into(),
            expires: Some(now + Duration::from_secs(1)),
            ..Entry::default()
        });
        board.items.record(Entry {
            id: "a".into(),
            kind: "sketch".to_string(),
            spec: json!({ "id": "a", "kind": "sketch" }),
            moved: Some(json!({ "id": "a", "seen": false })),
            picture: Some(Picture {
                run: 7,
                tags: "<svg>".into(),
                is_finished: false,
            }),
            ..Entry::default()
        });
        let script = board.replay(now + Duration::from_secs(2));
        let mut from = 0;
        for part in [
            "Stage.clear();",
            "Stage.job(\"Work\");",
            "Stage.show(",
            "Stage.follow([{\"id\":\"a\",\"seen\":false}]);",
            "Stage.paint(\"a\",7,\"<svg>\");",
        ] {
            from += script[from..].find(part).expect(part) + part.len();
        }
        assert!(!script.contains("over"));
        // The painter goes on with the picture it began.
        assert!(!script.contains("painted"));
    }
}
