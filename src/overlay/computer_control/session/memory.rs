//! Rolling session computer memory with on-demand historical recall.
//!
//! Keeps a bounded in-memory timeline of recent user inputs, actions, replies,
//! window/URL transitions, and timestamped screenshots so context compression
//! never erases earlier screen state. Exposed to Live via `recall_history` and
//! summarized for System-2 post-action reflection.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const MAX_EVENTS: usize = 120;
const MAX_FRAMES: usize = 40;
const MAX_RECALL_LINES: usize = 30;
const MAX_RECALL_FRAMES: usize = 3;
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

#[derive(Clone)]
struct MemoryFrame {
    wall_ts: String,
    at: Instant,
    turn: u32,
    label: &'static str,
    window: String,
    jpeg: Vec<u8>,
}

/// Output of one `recall_history` query.
pub(super) struct RecallResult {
    pub summary: Value,
    pub frames: Vec<Vec<u8>>,
}

/// Bounded in-memory timeline for one Computer Control session.
#[derive(Default)]
pub(super) struct Memory {
    turn: u32,
    events: VecDeque<MemoryEvent>,
    frames: VecDeque<MemoryFrame>,
}

/// The `recall_history` tool declared to Live.
pub(super) fn tool() -> Value {
    json!({
        "name": "recall_history",
        "description": "Retrieve earlier timestamped actions, spoken exchanges, window/URL \
            changes, and sampled past screenshots from this session's rolling memory (survives \
            context compression). Filter by keyword, recent minutes, or turn range.",
        "parameters": { "type": "OBJECT", "properties": {
            "query": { "type": "STRING", "description": "Optional case-insensitive keyword to match against past actions, windows, URLs, or notes." },
            "last_minutes": { "type": "INTEGER", "description": "Optional lookback window in minutes (1..60)." },
            "turns": { "type": "STRING", "description": "Optional turn range such as \"1-5\" or single turn \"3\"." },
            "include_frames": { "type": "BOOLEAN", "description": "Attach up to 3 evenly sampled past screenshots from the matched interval (default true)." }
        }}
    })
}

impl Memory {
    pub(super) fn next_turn(&mut self) {
        self.turn = self.turn.saturating_add(1);
    }

    pub(super) fn record_event(
        &mut self,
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
            wall_ts: wall_clock(),
            at: Instant::now(),
            turn: self.turn,
            kind,
            window: truncate(window, 80),
            url: url.map(|u| truncate(u, 140)),
            summary: truncate(trimmed, MAX_SUMMARY_CHARS),
        });
    }

    pub(super) fn record_frame(&mut self, label: &'static str, window: &str, jpeg: &[u8]) {
        if jpeg.is_empty() {
            return;
        }
        if self.frames.len() >= MAX_FRAMES {
            self.frames.pop_front();
        }
        self.frames.push_back(MemoryFrame {
            wall_ts: wall_clock(),
            at: Instant::now(),
            turn: self.turn,
            label,
            window: truncate(window, 80),
            jpeg: jpeg.to_vec(),
        });
    }

    /// Compact recent action/event digest for System-2 reflection.
    pub(super) fn recent_digest(&self, max_entries: usize) -> String {
        let start = self.events.len().saturating_sub(max_entries);
        self.events
            .iter()
            .skip(start)
            .map(format_event_line)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Answer a `recall_history` tool call with chronological entries and up to
    /// 3 evenly sampled past screenshots.
    pub(super) fn recall(&self, args: &Value) -> Result<RecallResult, String> {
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
        let include_frames = args
            .get("include_frames")
            .and_then(Value::as_bool)
            .unwrap_or(true);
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

        let mut frames = Vec::new();
        let mut frame_notes = Vec::new();
        if include_frames {
            let matched_turns: Vec<u32> = matched_events.iter().map(|ev| ev.turn).collect();
            let candidates: Vec<&MemoryFrame> = self
                .frames
                .iter()
                .filter(|f| cutoff.is_none_or(|d| f.at.elapsed() <= d))
                .filter(|f| turn_range.is_none_or(|(a, b)| f.turn >= a && f.turn <= b))
                .filter(|f| {
                    query.as_deref().is_none_or(|q| {
                        f.window.to_ascii_lowercase().contains(q) || matched_turns.contains(&f.turn)
                    })
                })
                .collect();
            for frame in sample_evenly(&candidates, MAX_RECALL_FRAMES) {
                frame_notes.push(format!(
                    "[{}] T{} {} ({})",
                    frame.wall_ts, frame.turn, frame.label, frame.window
                ));
                frames.push(frame.jpeg.clone());
            }
        }

        Ok(RecallResult {
            summary: json!({
                "status": "done",
                "current_turn": self.turn,
                "matched_entries": lines.len(),
                "entries": lines,
                "attached_frames": frame_notes,
            }),
            frames,
        })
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
            .map_err(|_| format!("invalid turn range {raw:?}"))?;
        Ok((start.min(end), start.max(end)))
    } else {
        let single = raw
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("invalid turn number {raw:?}"))?;
        Ok((single, single))
    }
}

fn sample_evenly<'a, T>(items: &[&'a T], limit: usize) -> Vec<&'a T> {
    if items.len() <= limit || limit == 0 {
        return items.to_vec();
    }
    if limit == 1 {
        return vec![*items.last().unwrap()];
    }
    let last = items.len() - 1;
    (0..limit)
        .map(|i| items[(i * last) / (limit - 1)])
        .collect()
}

fn wall_clock() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

fn truncate(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_filters_by_query_turn_range_and_samples_frames() {
        let mut mem = Memory::default();
        for t in 1..=6 {
            mem.next_turn();
            let note = if t % 2 == 0 {
                format!("checked invoice total {t}")
            } else {
                format!("opened editor tab {t}")
            };
            mem.record_event("action", &note, "Browser", Some("https://example.test"));
            mem.record_frame("tool_view", "Browser", &[t as u8; 8]);
        }

        let by_query = mem.recall(&json!({ "query": "invoice" })).unwrap();
        assert_eq!(by_query.summary["matched_entries"], 3);
        assert_eq!(by_query.frames.len(), 3);

        let by_turns = mem.recall(&json!({ "turns": "2-4" })).unwrap();
        assert_eq!(by_turns.summary["matched_entries"], 3);
        assert_eq!(by_turns.frames.len(), 3);

        let sampled = mem.recall(&json!({ "include_frames": true })).unwrap();
        assert_eq!(sampled.frames.len(), MAX_RECALL_FRAMES);
        assert_eq!(sampled.frames[0][0], 1);
        assert_eq!(sampled.frames[2][0], 6);
    }

    #[test]
    fn ring_buffer_caps_events_and_frames() {
        let mut mem = Memory::default();
        for i in 0..(MAX_EVENTS + 15) {
            mem.record_event("action", &format!("step {i}"), "App", None);
        }
        for i in 0..(MAX_FRAMES + 10) {
            mem.record_frame("view", "App", &[i as u8; 4]);
        }
        assert_eq!(mem.events.len(), MAX_EVENTS);
        assert_eq!(mem.frames.len(), MAX_FRAMES);
    }
}
