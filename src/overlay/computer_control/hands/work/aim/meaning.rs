//! Whether two names mean the same thing: questions to the judge, each with the
//! score that was measured for it.

use std::time::{Duration, Instant};

use anyhow::Result;

use super::super::{Run, Trouble, window_title};
use crate::overlay::computer_control::diary;
use crate::overlay::computer_control::eyes::{Control, Spot, attended};
use crate::overlay::computer_control::judge::{Evidence, Judge};

const ANSWER_WITHIN: Duration = Duration::from_millis(1500);
/// The judge keeps its time itself; this is for a connection that does not.
const GIVE_UP_AFTER: Duration = Duration::from_millis(500);
/// Measured on 16 names in two programs: every right control scored 0.92 or
/// more, the only wrong one 0.59.
const SURE_FROM: f64 = 0.9;
const WHICH: &str =
    "Which of the controls that are on the screen is the one it means, under another name?";
/// Measured on 24 pairs of a drawn thing and the area it was pointed at: where
/// it belongs scored 0.84 or more, elsewhere 0.53 at most.
const EXPECTED: &str = "Is that a place where one would expect the thing the assistant means?";
const EXPECTED_FROM: f64 = 0.7;
/// Measured on 34 pairs in many programs: the right thing under another name or
/// description scored 0.56 or more, a neighbour 0.02 at most.
const SAME: &str = "Is what lies there the thing the assistant means, only under another name or \
    description? A neighbour with a similar purpose is no.";
const SAME_FROM: f64 = 0.3;
const NONE: &str = "None of these is that control";
/// Measured on 45 pairs of names: a different command
/// scored 0.11 at most, the same control with more or fewer words 0.40 or more.
const BOTH: &str = "Do both names mean the same control? One may be written shorter, or with the \
    kind of control, its keys or its state added. Two different commands of a program are no, even \
    when one name is a part of the other.";
const BOTH_FROM: f64 = 0.25;
/// Needed when the place the model gave is not on that control. The same
/// control under a longer or shorter name scored 0.40 or more.
const BOTH_FROM_ELSEWHERE: f64 = 0.38;

impl Run<'_> {
    /// Ask the judge without letting go of the reins. `None` when there is no
    /// answer in time.
    pub(in super::super) fn judged<T: Send + 'static>(
        &self,
        within: Duration,
        ask: impl FnOnce(&Judge) -> Result<T> + Send + 'static,
    ) -> Result<Option<T>, Trouble> {
        let judge = self.worker.judge.clone();
        let until = Instant::now() + within + GIVE_UP_AFTER;
        let check = || Ok::<(), Trouble>(self.reins().check()?);
        let answer = attended(until, check, move || ask(&judge))?;
        Ok(answer.and_then(|answer| {
            answer
                .inspect_err(|error| {
                    crate::log_info!("[Control] the judge said nothing: {error:#}")
                })
                .ok()
        }))
    }

    /// What lies at a place can be the thing meant. Without an answer it counts
    /// as that: the place was given for a reason.
    pub(super) fn could_be(&self, name: &str, there: &Control) -> Result<bool, Trouble> {
        let (question, enough, lies) = match is_area(there) {
            true => (EXPECTED, EXPECTED_FROM, "It points into the area"),
            false => (SAME, SAME_FROM, "At the place it points to lies the"),
        };
        let there = format!("{lies} {} {:?}", there.kind, there.name);
        let same = self.compare(name, there, question)?;
        Ok(same.is_none_or(|same| same >= enough))
    }

    /// Without an answer the names count as different: the model can still give
    /// the name as it reads on the screen.
    pub(super) fn means_the_same(
        &self,
        name: &str,
        spot: &Spot,
        is_there: bool,
    ) -> Result<bool, Trouble> {
        let there = format!(
            "The closest name on the screen is the {} {:?}",
            spot.kind, spot.name
        );
        let enough = match is_there {
            true => BOTH_FROM,
            false => BOTH_FROM_ELSEWHERE,
        };
        let same = self.compare(name, there, BOTH)?;
        Ok(same.is_some_and(|same| same >= enough))
    }

    fn compare(
        &self,
        name: &str,
        there: String,
        question: &'static str,
    ) -> Result<Option<f64>, Trouble> {
        let situation = format!(
            "An assistant wants to use {name:?} in the window {:?}. {there}.",
            window_title()
        );
        let same = self.judged(ANSWER_WITHIN, move |judge| {
            let evidence = Evidence::default().text(&situation);
            let [same] = judge.ask(evidence, [question], ANSWER_WITHIN)?;
            Ok(same)
        })?;
        if let Some(same) = same {
            diary::note("  same", || format!("{same:.2} {name:?}: {there}"));
        }
        Ok(same)
    }

    /// Which of `names` is the control `name`, if that is sure.
    pub(super) fn same_thing(
        &self,
        name: &str,
        names: &[String],
    ) -> Result<Option<usize>, Trouble> {
        let situation = format!(
            "An assistant wants to use the control {name:?} in the window {:?}. No control on \
             the screen has exactly this name.",
            window_title()
        );
        let options = names.to_vec();
        let choice = self.judged(ANSWER_WITHIN, move |judge| {
            let evidence = Evidence::default().text(&situation);
            judge.choose(evidence, WHICH, &options, NONE, ANSWER_WITHIN)
        })?;
        diary::note("  meant", || {
            let choice = choice.flatten().map(|(at, sure)| (&names[at], sure));
            format!("{name:?} -> {choice:?}")
        });
        Ok(choice
            .flatten()
            .filter(|&(_, sure)| sure >= SURE_FROM)
            .map(|(at, _)| at))
    }
}

/// An area can contain unnamed targets.
fn is_area(control: &Control) -> bool {
    matches!(control.kind, "" | "item")
}
