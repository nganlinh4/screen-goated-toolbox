//! Semantic target comparison via Decision 2, including enclosing owner,
//! current user goal, and previously rejected targets so retries stay grounded.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::diary;
use crate::eyes_shared::{Spot, attended};
use crate::judge::{Evidence, Judge};
use crate::types::{Control, RejectedTarget, Trouble};

const ANSWER_WITHIN: Duration = Duration::from_millis(1500);
/// The judge keeps its time itself; this is for a connection that does not.
const GIVE_UP_AFTER: Duration = Duration::from_millis(500);
/// Measured on 16 names in two programs: every right control scored 0.92 or
/// more, the only wrong one 0.59.
pub const SURE_FROM: f64 = 0.9;
const WHICH: &str =
    "Which of the controls that are on the screen is the one it means, under another name?";
/// Measured on 24 pairs of a drawn thing and the area it was pointed at: where
/// it belongs scored 0.84 or more, elsewhere 0.53 at most.
const EXPECTED: &str = "Is that a place where one would expect the thing the assistant means?";
const EXPECTED_FROM: f64 = 0.7;
/// Measured on 34 pairs in many programs: the right thing under another name or
/// description scored 0.56 or more, a neighbour 0.02 at most.
const SAME: &str = "Is what lies there the thing the assistant means, only under another name or \
    description? A neighbour belonging to a different entry or with a similar purpose is no.";
const SAME_FROM: f64 = 0.3;
const NONE: &str = "None of these is that control";
/// Measured on 45 pairs of names: a different command
/// scored 0.11 at most, the same control with more or fewer words 0.40 or more.
const BOTH: &str = "Do both names mean the same control (including owner context when given)? One \
    may be written shorter, or with the kind of control, its keys or its state added. Two different \
    commands or controls from different entries are no, even when one name is a part of the other.";
const BOTH_FROM: f64 = 0.25;
/// Needed when the place the model gave is not on that control. The same
/// control under a longer or shorter name scored 0.40 or more.
const BOTH_FROM_ELSEWHERE: f64 = 0.38;

/// Ask the judge without letting go of the reins. `None` when there is no
/// answer in time.
pub fn judged<T: Send + 'static>(
    judge: &Judge,
    within: Duration,
    check: impl Fn() -> Result<(), Trouble>,
    ask: impl FnOnce(&Judge) -> Result<T> + Send + 'static,
) -> Result<Option<T>, Trouble> {
    let judge = judge.clone();
    let until = Instant::now() + within + GIVE_UP_AFTER;
    let answer = attended(until, check, move || ask(&judge))?;
    Ok(answer.and_then(|res| res.ok()))
}

/// Grounded provenance describing the target the assistant intends to act on.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeaningQuery<'a> {
    pub window_title: &'a str,
    pub name: &'a str,
    pub owner: Option<&'a str>,
    pub goal: Option<&'a str>,
    pub rejected: &'a [RejectedTarget],
}

/// Format owner, goal, and rejected-target provenance for semantic Decision 2 queries.
pub fn format_meaning_context(query: &MeaningQuery<'_>, detail: &str) -> String {
    let mut text = format!(
        "An assistant wants to use {:?} in the window {:?}.",
        query.name, query.window_title
    );
    if let Some(owner) = query.owner.filter(|s| !s.trim().is_empty()) {
        let _ = write!(text, " Expected entry/container owner: {owner:?}.");
    }
    if let Some(goal) = query.goal.filter(|s| !s.trim().is_empty()) {
        let _ = write!(text, " Goal: {goal:?}.");
    }
    if !detail.trim().is_empty() {
        let _ = write!(text, " {detail}.");
    }
    if !query.rejected.is_empty() {
        text.push_str(" Previously rejected targets on this task (do NOT pick these again):");
        for item in query.rejected.iter().take(6) {
            let _ = write!(text, " [{} {:?}", item.resolved_kind, item.resolved_name);
            if let Some(owner) = &item.owner {
                let _ = write!(text, " in {owner:?}");
            }
            if let Some(dest) = &item.dest_url {
                let _ = write!(text, " -> {dest}");
            }
            let _ = write!(text, " ({})]", item.reason);
        }
    }
    text
}

/// What lies at a place can be the thing meant. Without an answer it counts
/// as that: the place was given for a reason.
pub fn could_be(
    judge: &Judge,
    query: &MeaningQuery<'_>,
    there: &Control,
    check: impl Fn() -> Result<(), Trouble>,
) -> Result<bool, Trouble> {
    let (question, enough, prefix) = match is_area(there) {
        true => (EXPECTED, EXPECTED_FROM, "It points into the area"),
        false => (SAME, SAME_FROM, "At the place it points to lies the"),
    };
    let mut detail = format!("{prefix} {} {:?}", there.kind, there.name);
    if let Some(cand_owner) = there.owner.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = write!(detail, " belonging to {cand_owner:?}");
    }
    let same = compare(judge, query, &detail, question, check)?;
    Ok(same.is_none_or(|score| score >= enough))
}

/// Without an answer the names count as different: the model can still give
/// the name as it reads on the screen.
pub fn means_the_same(
    judge: &Judge,
    query: &MeaningQuery<'_>,
    spot: &Spot,
    is_there: bool,
    check: impl Fn() -> Result<(), Trouble>,
) -> Result<bool, Trouble> {
    let mut detail = format!(
        "The closest name on the screen is the {} {:?}",
        spot.kind, spot.name
    );
    if let Some(spot_owner) = spot.owner.as_deref().filter(|s| !s.trim().is_empty()) {
        let _ = write!(detail, " belonging to {spot_owner:?}");
    }
    let enough = if is_there {
        BOTH_FROM
    } else {
        BOTH_FROM_ELSEWHERE
    };
    let same = compare(judge, query, &detail, BOTH, check)?;
    Ok(same.is_some_and(|score| score >= enough))
}

/// Which of `names` is the control `name`, if that is sure.
pub fn same_thing(
    judge: &Judge,
    query: &MeaningQuery<'_>,
    names: &[String],
    check: impl Fn() -> Result<(), Trouble>,
) -> Result<Option<usize>, Trouble> {
    let situation = format_meaning_context(query, "No control on the screen has exactly this name");
    let options = names.to_vec();
    let choice = judged(judge, ANSWER_WITHIN, check, move |judge| {
        let evidence = Evidence::default().text(&situation);
        judge.choose(evidence, WHICH, &options, NONE, ANSWER_WITHIN)
    })?;
    diary::note("  meant", || {
        let chosen = choice.flatten().map(|(at, sure)| (&names[at], sure));
        format!("{:?} -> {chosen:?}", query.name)
    });
    Ok(choice
        .flatten()
        .filter(|&(_, sure)| sure >= SURE_FROM)
        .map(|(at, _)| at))
}

fn compare(
    judge: &Judge,
    query: &MeaningQuery<'_>,
    detail: &str,
    question: &'static str,
    check: impl Fn() -> Result<(), Trouble>,
) -> Result<Option<f64>, Trouble> {
    let situation = format_meaning_context(query, detail);
    let same = judged(judge, ANSWER_WITHIN, check, move |judge| {
        let evidence = Evidence::default().text(&situation);
        let [score] = judge.ask(evidence, [question], ANSWER_WITHIN)?;
        Ok(score)
    })?;
    if let Some(score) = same {
        diary::note("  same", || {
            format!("{score:.2} {:?}: {detail}", query.name)
        });
    }
    Ok(same)
}

/// An area can contain unnamed targets.
fn is_area(control: &Control) -> bool {
    matches!(control.kind.as_str(), "" | "item")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_includes_owner_goal_and_rejected_targets() {
        let rejected = [RejectedTarget {
            resolved_name: "Open".to_string(),
            resolved_kind: "link".to_string(),
            owner: Some("Row 1".to_string()),
            dest_url: Some("https://example.test/1".to_string()),
            reason: "wrong item".to_string(),
            ..RejectedTarget::default()
        }];
        let query = MeaningQuery {
            window_title: "App",
            name: "Open",
            owner: Some("Row 2"),
            goal: Some("Inspect Row 2 details"),
            rejected: &rejected,
        };
        let text = format_meaning_context(
            &query,
            "At the place lies link \"Open\" belonging to \"Row 2\"",
        );
        assert!(text.contains("Expected entry/container owner: \"Row 2\""));
        assert!(text.contains("Goal: \"Inspect Row 2 details\""));
        assert!(text.contains("Previously rejected targets"));
        assert!(text.contains("in \"Row 1\""));
        assert!(text.contains("-> https://example.test/1"));
        assert!(text.contains("(wrong item)"));
    }

    #[test]
    fn area_distinguishes_containers_from_specific_controls() {
        let container = Control {
            kind: "item".to_string(),
            ..Control::default()
        };
        let button = Control {
            kind: "button".to_string(),
            ..Control::default()
        };
        assert!(is_area(&container));
        assert!(!is_area(&button));
    }
}
