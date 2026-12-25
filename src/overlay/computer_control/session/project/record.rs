//! What a job did so far, and how much of it each reader gets.
//!
//! Tool answers can be long. The latest one is what the next decision depends
//! on, so it is kept nearly whole. Older ones shrink, but none disappears.

use serde_json::Value;

const LATEST_CHARS: usize = 16_000;
const RECENT: usize = 2;
const RECENT_CHARS: usize = 4_000;
const OLDER_CHARS: usize = 600;
/// The voice model only has to tell how far the job came.
const BRIEF_CHARS: usize = 300;
const RESULT_CHARS: usize = 1_500;
/// A longer value follows after all short ones.
const SHORT_VALUE_CHARS: usize = 200;
/// Fields that say how a request went, not what it found.
const BOOKKEEPING: [&str; 5] = ["status", "finished_steps", "of", "zoomed", "pictures"];
/// Fields that only the one who wrote the program needs.
const OF_PROGRAMS: [&str; 2] = ["program", "took_seconds"];

const SEEN_CHARS: usize = 400;

#[derive(Default)]
pub(super) struct Record {
    entries: Vec<Entry>,
    /// How many of them tell of work before this job.
    earlier: usize,
}

struct Entry {
    /// What the screen showed before it. Later rounds never see that picture.
    seen: String,
    report: String,
}

impl Record {
    pub(super) fn starting_with(report: Option<String>) -> Self {
        let mut record = Self::default();
        if let Some(report) = report {
            record.add("", report);
            record.earlier = 1;
        }
        record
    }

    pub(super) fn add(&mut self, seen: &str, report: String) {
        self.entries.push(Entry {
            seen: shorten(seen, SEEN_CHARS),
            report,
        });
    }

    /// How often this very step was reported already.
    pub(super) fn times(&self, summary: &str) -> usize {
        let start = format!("- {summary} => ");
        self.entries
            .iter()
            .filter(|entry| entry.report.starts_with(&start))
            .count()
    }

    /// Every entry for the worker that decides what comes next.
    pub(super) fn in_full(&self) -> String {
        let latest = self.entries.len().saturating_sub(1);
        let lines: Vec<String> = self
            .entries
            .iter()
            .enumerate()
            .map(|(at, entry)| {
                let limit = match latest - at {
                    0 => LATEST_CHARS,
                    age if age <= RECENT => RECENT_CHARS,
                    _ => OLDER_CHARS,
                };
                let report = shorten(&entry.report, limit);
                match entry.seen.as_str() {
                    "" => report,
                    seen => format!("- Seen: {seen}\n{report}"),
                }
            })
            .collect();
        lines.join("\n")
    }

    /// The last `count` entries for the voice model.
    pub(super) fn brief(&self, count: usize) -> Vec<String> {
        Self::shortened(&self.entries, count)
    }

    /// The same without the work before this job.
    pub(super) fn own_steps(&self, count: usize) -> Vec<String> {
        Self::shortened(&self.entries[self.earlier..], count)
    }

    fn shortened(entries: &[Entry], count: usize) -> Vec<String> {
        entries[entries.len().saturating_sub(count)..]
            .iter()
            .map(|entry| shorten(&entry.report, BRIEF_CHARS))
            .collect()
    }
}

/// One entry: what was asked for and what came of it.
pub(super) fn entry(summary: &str, answer: &Value) -> String {
    let status = answer["status"].as_str().unwrap_or("unknown");
    let ended = match (answer["finished_steps"].as_u64(), answer["of"].as_u64()) {
        (Some(finished), Some(of)) if status != "done" => {
            format!("{status} after {finished} of {of} steps")
        }
        _ => status.to_string(),
    };
    let found = facts(answer, LATEST_CHARS);
    if found.is_empty() {
        format!("- {summary} => {ended}")
    } else {
        format!("- {summary} => {ended}. {found}")
    }
}

/// What a finished request found out, for the voice model.
pub(super) fn result(summary: &str, answer: &Value) -> String {
    let mut told = answer.clone();
    if let Some(fields) = told.as_object_mut() {
        fields.retain(|name, _| !OF_PROGRAMS.contains(&name.as_str()));
    }
    let found = facts(&told, RESULT_CHARS);
    if found.is_empty() {
        format!("Completed: {summary}")
    } else {
        format!("{summary}: {found}")
    }
}

/// Everything an answer says beside its status. Short values come first, then
/// texts, then lists, so that a limit never lets one long field hide another.
fn facts(answer: &Value, limit: usize) -> String {
    let (mut short, mut texts, mut lists) = (Vec::new(), Vec::new(), Vec::new());
    for (name, value) in answer.as_object().into_iter().flatten() {
        if BOOKKEEPING.contains(&name.as_str()) || value.is_null() {
            continue;
        }
        let text = value
            .as_str()
            .map_or_else(|| value.to_string(), |text| text.trim().to_string());
        if text.is_empty() {
            continue;
        }
        match value {
            _ if text.chars().count() <= SHORT_VALUE_CHARS => short.push(format!("{name}: {text}")),
            Value::Array(items) => lists.push((name, items)),
            _ => texts.push((name, text)),
        }
    }
    let mut parts = vec![short.join("; ")];
    let mut left = limit.saturating_sub(parts[0].chars().count());
    let mut waiting = texts.len() + lists.len();
    // Two thirds for each field that others follow, all that is left for the last.
    let mut share = |left: usize| {
        waiting -= 1;
        if waiting == 0 { left } else { left * 2 / 3 }
    };
    for (name, text) in texts {
        let part = format!("{name}: {}", shorten(&text, share(left)));
        left = left.saturating_sub(part.chars().count());
        parts.push(part);
    }
    for (name, items) in lists {
        let part = format!("{name}: {}", first_items(items, share(left)));
        left = left.saturating_sub(part.chars().count());
        parts.push(part);
    }
    parts.retain(|part| !part.is_empty());
    parts.join("\n")
}

/// As many whole items as fit, and how many there are.
fn first_items(items: &[Value], limit: usize) -> String {
    let mut lines = Vec::new();
    let mut used = 0;
    for item in items {
        let line = item
            .as_str()
            .map_or_else(|| item.to_string(), str::to_string);
        used += line.chars().count() + 1;
        if used > limit {
            break;
        }
        lines.push(line);
    }
    if lines.len() < items.len() {
        lines.push(format!("[{} of {} shown]", lines.len(), items.len()));
    }
    lines.join("\n")
}

/// The beginning of `text`, saying so when the rest is missing.
fn shorten(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!(
            "{} [first {limit} of {} characters shown]",
            &text[..end],
            text.chars().count()
        ),
        None => text.to_string(),
    }
}

/// The end of `text`, where the latest words are.
pub(in crate::overlay::computer_control::session) fn keep_end(text: &str, limit: usize) -> String {
    let excess = text.chars().count().saturating_sub(limit);
    match text.char_indices().nth(excess) {
        Some((start, _)) if excess > 0 => format!("…{}", &text[start..]),
        _ => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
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
            record.add("", format!("{number} {}", "y".repeat(5_000)));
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
        record.add("the total is 42", "- click => done".to_string());
        assert_eq!(record.in_full(), "- Seen: the total is 42\n- click => done");
        assert_eq!(record.brief(1), ["- click => done"]);
    }

    #[test]
    fn the_same_step_is_counted_whatever_came_of_it() {
        let mut record = Record::default();
        for status in ["done", "problem"] {
            record.add("", entry("press a", &json!({ "status": status })));
        }
        record.add("", entry("press ab", &json!({ "status": "done" })));
        assert_eq!((record.times("press a"), record.times("press")), (2, 0));
    }

    #[test]
    fn the_latest_words_are_kept() {
        assert_eq!(keep_end("first and last", 4), "…last");
        assert_eq!(keep_end("all", 4), "all");
    }
}
