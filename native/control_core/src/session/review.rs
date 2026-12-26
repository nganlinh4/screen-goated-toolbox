//! An independent look at the screen before a job counts as done (`project`).
//!
//! A thinking model names clearly visible faults, and each fault must be
//! confirmed by two independent judgements (truth and visibility on screen).

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::json;

use super::mind::{STEADY, consult, sharp_picture_part};
use crate::host::{Cancel, HostRuntime, HostTransport};
use crate::judge::{Evidence, Judge};
use crate::types::PageText;
use crate::{diary, trace, trace_event};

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
const CLAIMS_VISIBLE: &str = "Does the assistant say that something can be seen on the screen \
    now, or that it was opened, shown or scrolled to?";
/// Measured on 11 visibility claims (>= 0.66) and 13 plain answers (<= 0.25); 0.50 separates them.
const CLAIMS_VISIBLE_FROM: f64 = 0.50;
const CLAIMS_WITHIN: Duration = Duration::from_secs(3);
const MOST_FAULTS: usize = 4;
const MOST_PAGE_CHARS: usize = 16_000;
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// Whether the assistant's answer claims something is visible on screen now or was opened/shown/scrolled to.
pub(crate) fn claims_screen_visibility(
    judge: &Judge,
    claimed: &str,
    cancel: &Cancel,
) -> Result<bool> {
    if claimed.trim().is_empty() {
        return Ok(false);
    }
    let text = format!("The assistant said: {claimed}");
    let evidence = Evidence::default().text(&text);
    let [score] =
        judge
            .with_cancel(cancel.clone())
            .ask(evidence, [CLAIMS_VISIBLE], CLAIMS_WITHIN)?;
    trace_event!(
        "event=visibility_claim score={score:.2} review={}",
        score >= CLAIMS_VISIBLE_FROM
    );
    Ok(score >= CLAIMS_VISIBLE_FROM)
}

/// Finished work, as someone who did not do it gets to see it.
pub(crate) struct Work<'a> {
    pub asked: &'a str,
    /// The record of what was carried out. A picture cannot show that something
    /// was never done.
    pub steps: &'a str,
    /// What the page in front says, also out of the picture (marked as off-screen when located).
    pub page: Option<&'a PageText>,
    pub claimed: &'a str,
    pub picture: &'a [u8],
}

impl Work<'_> {
    pub(crate) fn told(&self) -> String {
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
                "\nText of the page in front, also what is out of the picture (off-screen text \
                 may prove a factual answer about the page, but NEVER proves that something is \
                 currently visible on screen), {}",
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
pub(crate) fn faults(
    judge: &Judge,
    transport: &Arc<dyn HostTransport>,
    runtime: &Arc<dyn HostRuntime>,
    work: &Work<'_>,
    cancel: &Cancel,
) -> Result<Option<String>> {
    let Work {
        claimed, picture, ..
    } = *work;
    let words = work.told();
    let evidence = Evidence::default().picture(picture).text(&words);
    let [waits, mistake] =
        judge
            .with_cancel(cancel.clone())
            .ask(evidence, [WAITS, HAS_MISTAKE], ANSWER_WITHIN)?;
    trace_event!(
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
    let named = faults_in(&consult(transport, runtime, parts, STEADY, None, cancel)?);
    if named.is_empty() {
        return Ok(None);
    }
    let questions: Vec<String> = named
        .iter()
        .flat_map(|fault| [IS_TRUE, CAN_BE_SEEN].map(|question| format!("{question} {fault}")))
        .collect();
    let evidence = Evidence::default().sharp_picture(picture).text(&words);
    let likely = judge
        .with_cancel(cancel.clone())
        .ask_all(evidence, &questions, ANSWER_WITHIN)?;
    diary::note("faults", || format!("{likely:.2?} {named:?}"));
    let real: Vec<String> = named
        .into_iter()
        .zip(likely.as_chunks::<2>().0)
        .filter(|(_, likely)| likely[0] >= TRUE_FROM && likely[1] >= SEEN_FROM)
        .map(|(fault, _)| fault)
        .collect();
    trace_event!("event=screen_faults confirmed={}", real.len());
    trace::capture_json(
        "screen_review",
        json!({ "waits": waits, "mistake": mistake, "confirmed_faults": real }),
    );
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
    use crate::host::{HostLiveSocket, HttpResponse};
    use serde_json::Value;

    struct ScoreTransport(f64);
    impl HostTransport for ScoreTransport {
        fn http_post_json(
            &self,
            _: &str,
            _: &[(String, String)],
            _: &str,
            _: Duration,
            _: &Cancel,
        ) -> Result<HttpResponse> {
            Ok(HttpResponse {
                status: 200,
                body: json!({ "answers": { "n000": { "noul": self.0 } } }).to_string(),
            })
        }
        fn gemini_generate_stream(
            &self,
            _: &str,
            _: &str,
            _: &Value,
            _: Duration,
            _: &Cancel,
            _: &mut dyn FnMut(&str),
        ) -> Result<String> {
            Err(anyhow::anyhow!("unused"))
        }
        fn open_live_socket(
            &self,
            _: &str,
            _: &str,
            _: &Cancel,
        ) -> Result<Box<dyn HostLiveSocket>> {
            Err(anyhow::anyhow!("unused"))
        }
    }

    #[test]
    fn every_line_is_a_fault_unless_all_is_fine() {
        assert!(faults_in("OK.").is_empty());
        assert!(faults_in(" **ok** \n").is_empty());
        assert_eq!(
            faults_in("- The total is 0.\n\n* The title is missing."),
            ["The total is 0.", "The title is missing."]
        );
    }

    #[test]
    fn review_evidence_includes_marked_offscreen_text_with_visibility_caveat() {
        let page = PageText::from_visible_and_full(
            "Visible headline",
            "Visible headline\nOffscreen secret section far below",
            52,
            false,
        );
        let work = Work {
            asked: "Show the lower section",
            steps: "none",
            page: Some(&page),
            claimed: "The lower section is visible on screen.",
            picture: &[1, 2, 3],
        };
        let told = work.told();
        assert!(told.contains("Visible headline"));
        assert!(told.contains("[Visible on screen now]"));
        assert!(told.contains("[Off-screen — NOT currently visible on screen]"));
        assert!(told.contains("Offscreen secret section far below"));
        assert!(told.contains("NEVER proves that something is currently visible on screen"));
    }

    #[test]
    fn visibility_claim_threshold_separates_plain_answers_from_claims() {
        let cancel = Cancel::new();
        let plain = Judge::new("k".into(), Arc::new(ScoreTransport(0.25)));
        assert!(!claims_screen_visibility(&plain, "The total is 42.", &cancel).unwrap());
        let claim = Judge::new("k".into(), Arc::new(ScoreTransport(0.66)));
        assert!(claims_screen_visibility(&claim, "It is visible now.", &cancel).unwrap());
    }
}
