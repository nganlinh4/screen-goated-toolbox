//! Rolling session computer memory with on-demand historical recall.
//!
//! Keeps a bounded in-memory timeline of recent user inputs, actions, replies
//! and window/URL transitions, so that context compression never erases what
//! happened. Exposed to Live via `recall_history` and
//! summarized for System-2 post-action reflection.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const MAX_EVENTS: usize = 120;
const MAX_RECALL_LINES: usize = 30;
const MAX_SUMMARY_CHARS: usize = 240;

#[derive(Clone)]
struct MemoryEvent {
    wall_ts: String,
    at: Instant,
    turn: u32,
    kind: &'static str,
    window: String,
    url: Option<String>,
    summary: String,
}

/// Bounded in-memory timeline for one Computer Control session.
#[derive(Default)]
pub(crate) struct Memory {
    turn: u32,
    events: VecDeque<MemoryEvent>,
}

/// The `recall_history` tool declared to the live voice front-end.
pub(crate) fn tool() -> Value {
    json!({
        "name": "recall_history",
        "description": "Retrieve earlier timestamped actions, spoken exchanges, window/URL \
            changes from this session's rolling memory (survives context compression). Filter by keyword, recent minutes, or turn range.",
        "parameters": { "type": "OBJECT", "properties": {
            "query": { "type": "STRING", "description": "Optional case-insensitive keyword to match against past actions, windows, URLs, or notes." },
            "last_minutes": { "type": "INTEGER", "description": "Optional lookback window in minutes (1..60)." },
            "turns": { "type": "STRING", "description": "Optional turn range such as \"1-5\" or single turn \"3\"." }
        }}
    })
}

impl Memory {
    pub(crate) fn next_turn(&mut self) {
        self.turn = self.turn.saturating_add(1);
    }

    pub(crate) fn record_event(
        &mut self,
        wall_ts: String,
        kind: &'static str,
        summary: &str,
        window: &str,
        url: Option<&str>,
    ) {
        let trimmed = summary.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(MemoryEvent {
            wall_ts,
            at: Instant::now(),
            turn: self.turn,
            kind,
            window: truncate(window, 80),
            url: url.map(|u| truncate(u, 140)),
            summary: truncate(trimmed, MAX_SUMMARY_CHARS),
        });
    }

    /// Compact recent action/event digest for System-2 reflection.
    pub(crate) fn recent_digest(&self, max_entries: usize) -> String {
        let start = self.events.len().saturating_sub(max_entries);
        self.events
            .iter()
            .skip(start)
            .map(format_event_line)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Answer a `recall_history` tool call with chronological entries.
    pub(crate) fn recall(&self, args: &Value) -> Result<Value, String> {
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_ascii_lowercase);
        let last_minutes = args
            .get("last_minutes")
            .and_then(Value::as_u64)
            .map(|m| m.clamp(1, 60));
        let turn_range = args
            .get("turns")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(parse_turn_range)
            .transpose()?;
        let cutoff = last_minutes.map(|m| Duration::from_secs(m * 60));

        let matched_events: Vec<&MemoryEvent> = self
            .events
            .iter()
            .filter(|ev| cutoff.is_none_or(|d| ev.at.elapsed() <= d))
            .filter(|ev| turn_range.is_none_or(|(a, b)| ev.turn >= a && ev.turn <= b))
            .filter(|ev| {
                query.as_deref().is_none_or(|q| {
                    ev.summary.to_ascii_lowercase().contains(q)
                        || ev.window.to_ascii_lowercase().contains(q)
                        || ev
                            .url
                            .as_deref()
                            .is_some_and(|u| u.to_ascii_lowercase().contains(q))
                })
            })
            .collect();

        let keep_from = matched_events.len().saturating_sub(MAX_RECALL_LINES);
        let lines: Vec<String> = matched_events[keep_from..]
            .iter()
            .map(|ev| format_event_line(ev))
            .collect();

        Ok(json!({
            "status": "done",
            "current_turn": self.turn,
            "matched_entries": lines.len(),
            "entries": lines,
        }))
    }
}

fn format_event_line(ev: &MemoryEvent) -> String {
    let url = ev
        .url
        .as_deref()
        .map(|u| format!(" [{u}]"))
        .unwrap_or_default();
    let win = if ev.window.is_empty() {
        String::new()
    } else {
        format!(" ({})", ev.window)
    };
    format!(
        "[{}] T{} {}{}{}: {}",
        ev.wall_ts, ev.turn, ev.kind, win, url, ev.summary
    )
}

fn parse_turn_range(raw: &str) -> Result<(u32, u32), String> {
    if let Some((a, b)) = raw.split_once('-') {
        let start = a
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("invalid turn range {raw:?}"))?;
        let end = b
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("invalid turn number {raw:?}"))?;
        Ok((start.min(end), start.max(end)))
    } else {
        let single = raw
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("invalid turn number {raw:?}"))?;
        Ok((single, single))
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_filters_by_query_and_turn_range() {
        let mut mem = Memory::default();
        for t in 1..=6 {
            mem.next_turn();
            let note = if t % 2 == 0 {
                format!("checked record total {t}")
            } else {
                format!("opened editor tab {t}")
            };
            mem.record_event(
                "12:00:00".to_string(),
                "action",
                &note,
                "Browser",
                Some("https://example.test"),
            );
        }
        let matched = |args: Value| mem.recall(&args).unwrap()["matched_entries"].clone();
        assert_eq!(matched(json!({ "query": "record" })), 3);
        assert_eq!(matched(json!({ "turns": "2-4" })), 3);
        assert_eq!(matched(json!({})), 6);
    }

    #[test]
    fn the_oldest_events_make_room() {
        let mut mem = Memory::default();
        for i in 0..(MAX_EVENTS + 15) {
            mem.record_event(
                "12:00:00".to_string(),
                "action",
                &format!("step {i}"),
                "App",
                None,
            );
        }
        assert_eq!(mem.events.len(), MAX_EVENTS);
    }
}
