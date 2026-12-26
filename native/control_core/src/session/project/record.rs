//! What a job did so far, and how much of it each reader gets.
//!
//! Tool answers can be long. The latest one is what the next decision depends
//! on, so it is kept nearly whole. Older ones shrink, but none disappears.

use serde_json::Value;

use super::fingerprint::MutationScope;
use crate::types::{Area, ResolvedTargetInfo};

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
const SAME_SPOT_NORM_TOL: f32 = 25.0;
const SAME_AREA_IOU_MIN: f64 = 0.5;

#[derive(Clone, Debug, Default)]
pub(crate) struct AttemptTarget {
    pub from_url: Option<String>,
    pub mark: Option<String>,
    pub area: Option<Area>,
    pub model_point: Option<(f32, f32)>,
}

impl AttemptTarget {
    pub(crate) fn from_parts(
        from_url: Option<&str>,
        resolved: Option<&ResolvedTargetInfo>,
        model_point: Option<(f32, f32)>,
    ) -> Option<Self> {
        let mark = resolved.and_then(|r| r.mark.clone());
        let area = resolved.and_then(|r| r.area);
        let point = resolved.and_then(|r| r.model_point).or(model_point);
        if mark.is_none() && area.is_none() && point.is_none() {
            return None;
        }
        Some(Self {
            from_url: from_url.map(str::to_string),
            mark,
            area,
            model_point: point,
        })
    }

    fn matches_spot(&self, other: &Self) -> bool {
        if let (Some(a), Some(b)) = (self.from_url.as_deref(), other.from_url.as_deref())
            && a != b
        {
            return false;
        }
        if let (Some(am), Some(bm)) = (self.mark.as_deref(), other.mark.as_deref())
            && !am.is_empty()
            && am == bm
        {
            return true;
        }
        if let (Some(aa), Some(ba)) = (self.area, other.area)
            && aa.iou(ba) >= SAME_AREA_IOU_MIN
        {
            return true;
        }
        if let (Some((ax, ay)), Some((bx, by))) = (self.model_point, other.model_point)
            && (ax - bx).hypot(ay - by) <= SAME_SPOT_NORM_TOL
        {
            return true;
        }
        false
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RecordedOutcome {
    pub fingerprint: Option<u128>,
    pub scope: MutationScope,
    pub completed: bool,
}

#[derive(Default)]
pub(crate) struct Record {
    entries: Vec<Entry>,
    earlier: usize,
}

struct Entry {
    /// What the screen showed before it. Later rounds never see that picture.
    seen: String,
    report: String,
    target: Option<AttemptTarget>,
    unproductive: bool,
    fingerprint: Option<u128>,
    scope: MutationScope,
    completed: bool,
}

impl Record {
    pub(crate) fn starting_with(report: Option<String>) -> Self {
        let mut record = Self::default();
        if let Some(report) = report {
            record.add("", report, None, false);
            record.earlier = 1;
        }
        record
    }

    pub(crate) fn add(
        &mut self,
        seen: &str,
        report: String,
        target: Option<AttemptTarget>,
        unproductive: bool,
    ) {
        self.add_with_outcome(
            seen,
            report,
            target,
            unproductive,
            RecordedOutcome {
                fingerprint: None,
                scope: MutationScope::ReadOnly,
                completed: false,
            },
        );
    }

    pub(crate) fn add_with_outcome(
        &mut self,
        seen: &str,
        report: String,
        target: Option<AttemptTarget>,
        unproductive: bool,
        outcome: RecordedOutcome,
    ) {
        self.entries.push(Entry {
            seen: shorten(seen, SEEN_CHARS),
            report,
            target,
            unproductive,
            fingerprint: outcome.fingerprint,
            scope: outcome.scope,
            completed: outcome.completed,
        });
    }

    /// Marks the most recent recorded step as having led to a detour.
    pub(crate) fn mark_last_detoured(&mut self) {
        if let Some(entry) = self.entries.last_mut() {
            entry.unproductive = true;
            entry.completed = false;
        }
    }

    /// Fingerprints of prior operations that genuinely succeeded and have not
    /// been invalidated by a later overlapping or broad mutation.
    pub(crate) fn completed_fingerprints(&self) -> Vec<u128> {
        let mut later_scopes: Vec<MutationScope> = Vec::new();
        let mut valid = Vec::new();
        for entry in self.entries.iter().rev() {
            if entry.completed
                && let Some(fp) = entry.fingerprint
                && !later_scopes
                    .iter()
                    .any(|later| entry.scope.invalidated_by(*later))
            {
                valid.push(fp);
            }
            if entry.scope == MutationScope::Broad {
                break;
            }
            if entry.scope != MutationScope::ReadOnly && !later_scopes.contains(&entry.scope) {
                later_scopes.push(entry.scope);
            }
        }
        valid.reverse();
        valid
    }

    /// Exact summary repeat count.
    pub(crate) fn times(&self, summary: &str) -> usize {
        let start = format!("- {summary} => ");
        self.entries
            .iter()
            .filter(|entry| entry.report.starts_with(&start))
            .count()
    }

    /// Counts prior attempts matching either the exact summary OR an unproductive
    /// attempt (detour, problem, or `has_changed == Some(false)`) at the same
    /// `(from_url, mark/area)` or near-identical `(x, y)` coordinates.
    pub(crate) fn times_or_same_spot(
        &self,
        summary: &str,
        from_url: Option<&str>,
        resolved: Option<&ResolvedTargetInfo>,
        model_point: Option<(f32, f32)>,
    ) -> usize {
        let start = format!("- {summary} => ");
        let current = AttemptTarget::from_parts(from_url, resolved, model_point);
        self.entries
            .iter()
            .filter(|entry| {
                entry.report.starts_with(&start)
                    || (entry.unproductive
                        && current
                            .as_ref()
                            .zip(entry.target.as_ref())
                            .is_some_and(|(cur, prev)| cur.matches_spot(prev)))
            })
            .count()
    }

    /// Every entry for the worker that decides what comes next.
    pub(crate) fn in_full(&self) -> String {
        let latest = self.entries.len().saturating_sub(1);
        self.entries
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
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The last `count` entries for the voice model.
    pub(crate) fn brief(&self, count: usize) -> Vec<String> {
        Self::shortened(&self.entries, count)
    }

    /// The same without the work before this job.
    pub(crate) fn own_steps(&self, count: usize) -> Vec<String> {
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
pub(crate) fn entry(summary: &str, answer: &Value) -> String {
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
pub(crate) fn result(summary: &str, answer: &Value) -> String {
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

pub(crate) fn keep_end(text: &str, limit: usize) -> String {
    let excess = text.chars().count().saturating_sub(limit);
    match text.char_indices().nth(excess) {
        Some((start, _)) if excess > 0 => format!("…{}", &text[start..]),
        _ => text.to_string(),
    }
}

#[cfg(test)]
#[path = "record_tests.rs"]
mod tests;
