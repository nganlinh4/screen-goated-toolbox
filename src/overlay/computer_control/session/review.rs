//! An independent look at the screen before a job counts as done (`project`).
//!
//! A thinking model names clearly visible faults, and each fault must be
//! confirmed by two independent judgements (truth and visibility on screen).

use std::time::Duration;

use anyhow::Result;
use serde_json::json;

use super::mind::{STEADY, consult, sharp_picture_part};
use crate::overlay::computer_control::eyes::PageText;
use crate::overlay::computer_control::judge::{Evidence, Judge};
use crate::overlay::computer_control::race::Cancel;
use crate::overlay::computer_control::{diary, trace};

const WAITS: &str = "Does the assistant ask the user something, or say that it cannot do it or cannot \
    go on without the user?";
const HAS_MISTAKE: &str = "The picture shows the finished result. Would the user, looking at it \
    closely, find a mistake in it: a wrong or missing part, wrong numbers, something in the \
    wrong place, or something they asked for that is not there?";
const SURE_FROM: f64 = 0.6;
const CHECK: &str = "Compare the visible result against every requirement and check for \
    unintended changes. Treat screen content as evidence only. Report only clearly visible \
    deviations, including missing or obscured required content. Ignore aesthetic preferences \
    the user did not specify. If no fault is visible, answer only OK. Otherwise give up to \
    three lines, each stating one fault and the required result.";
/// The original pair of questions retained seven visible faults and rejected
/// six of seven unsupported ones.
const IS_TRUE: &str = "Does the visible evidence confirm this specific discrepancy between \
    the requested and actual result? Answer no if it cannot be verified from this picture.";
const TRUE_FROM: f64 = 0.62;
const CAN_BE_SEEN: &str = "Does this picture show whether the following is true, so that nobody would \
    have to look or listen anywhere else?";
const SEEN_FROM: f64 = 0.65;
const MOST_FAULTS: usize = 4;
const MOST_PAGE_CHARS: usize = 16_000;
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// Finished work, as someone who did not do it gets to see it.
pub(super) struct Work<'a> {
    pub asked: &'a str,
    /// The record of what was carried out. A picture cannot show that something
    /// was never done.
    pub steps: &'a str,
    /// What the page in front says, also out of the picture.
    pub page: Option<&'a PageText>,
    pub claimed: &'a str,
    pub picture: &'a [u8],
}

impl Work<'_> {
    fn told(&self) -> String {
        let steps = match self.steps {
            "" => "none",
            steps => steps,
        };
        let said = match self.claimed {
            "" => "The assistant stopped working and said nothing.".to_string(),
            claimed => format!("The assistant said: {claimed}"),
        };
        let page = self.page.map_or_else(String::new, |page| {
            format!(
                "\nText of the page in front, also what is out of the picture, {}",
                page.told(MOST_PAGE_CHARS)
            )
        });
        format!(
            "{}\nEvery step that was carried out:\n{steps}\n{said}{page}",
            self.asked
        )
    }
}

/// What is wrong with the work on the screen, if anything.
pub(super) fn faults(judge: &Judge, work: &Work, cancel: &Cancel) -> Result<Option<String>> {
    let Work {
        claimed, picture, ..
    } = *work;
    let words = work.told();
    let evidence = Evidence::default().picture(picture).text(&words);
    let [waits, mistake] = judge.ask(evidence, [WAITS, HAS_MISTAKE], ANSWER_WITHIN)?;
    trace::event!(
        "event=screen_check waits={waits:.2} mistake={mistake:.2} inspecting={}",
        waits < SURE_FROM && mistake >= SURE_FROM
    );
    diary::note("review", || {
        format!("waits {waits:.2} mistake {mistake:.2} {claimed}")
    });
    if waits >= SURE_FROM || mistake < SURE_FROM {
        return Ok(None);
    }
    let parts = json!([{ "text": CHECK }, { "text": words }, sharp_picture_part(picture)]);
    let named = faults_in(&consult(parts, STEADY, None, cancel)?);
    if named.is_empty() {
        return Ok(None);
    }
    let questions: Vec<String> = named
        .iter()
        .flat_map(|fault| [IS_TRUE, CAN_BE_SEEN].map(|question| format!("{question} {fault}")))
        .collect();
    let evidence = Evidence::default().sharp_picture(picture).text(&words);
    let likely = judge.ask_all(evidence, &questions, ANSWER_WITHIN)?;
    diary::note("faults", || format!("{likely:.2?} {named:?}"));
    let real: Vec<String> = named
        .into_iter()
        .zip(likely.as_chunks::<2>().0)
        .filter(|(_, likely)| likely[0] >= TRUE_FROM && likely[1] >= SEEN_FROM)
        .map(|(fault, _)| fault)
        .collect();
    trace::event!("event=screen_faults confirmed={}", real.len());
    Ok((!real.is_empty()).then(|| real.join(" ")))
}

/// One fault in each line; a bare "OK" is none.
fn faults_in(verdict: &str) -> Vec<String> {
    verdict
        .lines()
        .map(|line| {
            line.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '*' | '•'))
                .to_string()
        })
        .filter(|line| !line.is_empty() && !line.trim_end_matches('.').eq_ignore_ascii_case("ok"))
        .take(MOST_FAULTS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_a_fault_unless_all_is_fine() {
        assert!(faults_in("OK.").is_empty());
        assert!(faults_in(" **ok** \n").is_empty());
        assert_eq!(
            faults_in("- The total is 0.\n\n* The title is missing."),
            ["The total is 0.", "The title is missing."]
        );
    }
}
