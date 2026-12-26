//! What the user asked for lately.
//!
//! A brief continuation can depend on the preceding request.
//!
//! The live model forgets: in a long talk its oldest memories make room for new
//! ones, and the request is the oldest of all. So every result of its
//! work reminds it of the task and of what it did for it so far.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Bound the context by text volume as well as complete turns.
const MOST: usize = 16;
const MAX_HISTORY_CHARS: usize = 4_096;
const KEPT_FOR: Duration = Duration::from_secs(240);
const MOST_JOBS: usize = 12;
const MOST_JOB_CHARS: usize = 360;
const MOST_CLAIM_CHARS: usize = 600;

#[derive(Default)]
pub(crate) struct Requests {
    words: VecDeque<(Instant, String)>,
    /// What was done for them, the latest last.
    jobs: VecDeque<String>,
    last_assistant_reply: Option<(Instant, String)>,
    last_act_summary: Option<(Instant, String)>,
}

impl Requests {
    pub(crate) fn add(&mut self, words: &str) {
        if self.words.iter().all(|(at, _)| at.elapsed() >= KEPT_FOR) {
            self.jobs.clear();
            self.last_assistant_reply = None;
            self.last_act_summary = None;
        }
        if self.words.len() == MOST {
            self.words.pop_front();
        }
        self.words
            .push_back((Instant::now(), words.trim().to_string()));
    }

    /// Successive transcript fragments revise the same active utterance.
    pub(crate) fn revise_latest(&mut self, words: &str) {
        if let Some(latest) = self.words.back_mut() {
            *latest = (Instant::now(), words.trim().to_string());
        } else {
            self.add(words);
        }
    }

    /// Only the latest active user utterance, for stall checks.
    pub(crate) fn latest(&self) -> Option<&str> {
        self.words
            .iter()
            .rev()
            .find(|(at, words)| at.elapsed() < KEPT_FOR && !words.is_empty())
            .map(|(_, words)| words.as_str())
    }

    /// Record the latest spoken assistant reply so follow-up disputes can be checked.
    pub(crate) fn note_assistant_reply(&mut self, reply: &str) {
        let trimmed = reply.trim();
        if !trimmed.is_empty() {
            self.last_assistant_reply = Some((
                Instant::now(),
                trimmed.chars().take(MOST_CLAIM_CHARS).collect(),
            ));
        }
    }

    /// Record the latest `act` result summary so follow-up disputes can be checked.
    pub(crate) fn note_act_summary(&mut self, summary: &str) {
        let trimmed = summary.trim();
        if !trimmed.is_empty() {
            self.last_act_summary = Some((
                Instant::now(),
                trimmed.chars().take(MOST_CLAIM_CHARS).collect(),
            ));
        }
    }

    pub(crate) fn last_assistant_reply(&self) -> Option<&str> {
        self.last_assistant_reply
            .as_ref()
            .filter(|(at, _)| at.elapsed() < KEPT_FOR)
            .map(|(_, text)| text.as_str())
    }

    pub(crate) fn last_act_summary(&self) -> Option<&str> {
        self.last_act_summary
            .as_ref()
            .filter(|(at, _)| at.elapsed() < KEPT_FOR)
            .map(|(_, text)| text.as_str())
    }

    /// For someone who has to judge whether a task was done.
    pub(crate) fn told(&self) -> String {
        let mut recent = Vec::new();
        let mut budget = MAX_HISTORY_CHARS;
        for (at, words) in self.words.iter().rev() {
            if at.elapsed() >= KEPT_FOR || words.is_empty() {
                continue;
            }
            let Some(left) = budget.checked_sub(words.chars().count()) else {
                if recent.is_empty() {
                    recent.push(words.as_str());
                }
                break;
            };
            budget = left;
            recent.push(words.as_str());
        }
        recent.reverse();
        match recent.as_slice() {
            [] => String::new(),
            [only] => format!("The user asked: {only}"),
            [before @ .., last] => format!(
                "Earlier the user said: {}\nThe user said last: {last}",
                before.join(" / ")
            ),
        }
    }

    pub(crate) fn worked(&mut self, job: &str, result: &str) {
        if self.jobs.len() == MOST_JOBS {
            self.jobs.pop_front();
        }
        let line = format!("{job}: {result}");
        self.jobs
            .push_back(line.chars().take(MOST_JOB_CHARS).collect());
    }

    pub(crate) fn history(&self) -> String {
        let jobs: Vec<&str> = self.jobs.iter().map(String::as_str).collect();
        jobs.join("; ")
    }

    pub(crate) fn reminder(&self) -> String {
        format!(
            "{}\nWhat you did for it so far: {}",
            self.told(),
            self.history()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_returns_only_the_most_recent_utterance() {
        let mut requests = Requests::default();
        assert_eq!(requests.latest(), None);
        requests.add("first task");
        requests.add("second feedback");
        assert_eq!(requests.latest(), Some("second feedback"));
        assert!(requests.told().contains("first task"));
        assert!(requests.told().contains("second feedback"));
    }

    #[test]
    fn retains_prior_claim_and_act_summary_within_window() {
        let mut requests = Requests::default();
        requests.add("show the item");
        requests.note_act_summary("done; reported item present");
        requests.note_assistant_reply("The item is shown on screen.");
        assert_eq!(
            requests.last_act_summary(),
            Some("done; reported item present")
        );
        assert_eq!(
            requests.last_assistant_reply(),
            Some("The item is shown on screen.")
        );
    }

    #[test]
    fn an_answer_does_not_push_out_the_task() {
        let mut requests = Requests::default();
        assert_eq!(requests.told(), "");
        requests.add("make a sheet ");
        assert_eq!(requests.told(), "The user asked: make a sheet");
        requests.add("yes");
        assert!(requests.told().contains("make a sheet"));
        for number in 0..MOST {
            requests.add(&number.to_string());
        }
        assert!(!requests.told().contains("make a sheet"));
    }

    #[test]
    fn a_long_task_is_remembered_with_its_steps() {
        let mut requests = Requests::default();
        requests.add("make a chart and a slide");
        requests.worked("Make the chart", "done");
        requests.worked("Open the slides", "nothing is called \"New\"");
        let reminder = requests.reminder();
        assert!(reminder.starts_with("The user asked: make a chart and a slide"));
        assert!(
            reminder.ends_with("Make the chart: done; Open the slides: nothing is called \"New\"")
        );
        for _ in 0..MOST_JOBS {
            requests.worked("Later", "done");
        }
        assert!(!requests.reminder().contains("Make the chart"));
    }
}
