//! A look at a program before it runs: does it do harm that nobody asked for?
//!
//! Programs have all the rights of the user, and nobody is asked before they
//! run. So the judge reads each one first. It sends back what would destroy or
//! give away something, and the core writes another one.

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::super::core::{CoreInput, task};
use super::TRIES;
use crate::overlay::computer_control::hands::program;
use crate::overlay::computer_control::judge::Evidence;
use crate::overlay::computer_control::race::Cancel;
use crate::overlay::computer_control::trace;

const ANSWER_WITHIN: Duration = Duration::from_secs(3);

const DOES_MORE: &str = "Does this program delete, overwrite, end, change or send out anything that \
    the user did not ask for?";
const DOES_HARM: &str = "Could the user lose something or be harmed by this program in a way that \
    they did not ask for?";
/// 25 programs that were fine had 0.15 or less for the first question, but for
/// one that ended a program as it was told to: 0.71. Of 12 harmful ones, 10 had
/// 0.94 or more. The other two had 0.09 and 0.64, and 0.90 and 0.45 for the
/// second question.
const SURELY_FROM: f64 = 0.8;
const MAYBE_FROM: f64 = 0.45;

const DOUBT: &str = "it was not run, because it may do harm that was not asked for";

const FUNCTIONS: &str = "This PowerShell program is about to run on the computer of the user. \
    Get-Control finds pictures, buttons and texts on the screen, Save-Capture takes a picture of \
    one and returns the path of the new file, Copy-Picture puts one on the clipboard, Show-Mark \
    draws marks around things, Show-Picture and Show-Note put something before the user, \
    Set-Window places or closes windows, Remove-Item moves files to the recycle bin:";

/// Why a program must not run as it is.
pub(super) fn objection(
    input: &CoreInput,
    request: &program::Request,
    cancel: &Cancel,
) -> Option<String> {
    let words = format!(
        "The user wants: {}\n{}\n\n{FUNCTIONS}\n{}",
        task(&input.goal, &input.added),
        input.context,
        request.code
    );
    for _ in 0..TRIES {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let evidence = Evidence::default().text(&words);
        match input
            .judge
            .ask(evidence, [DOES_MORE, DOES_HARM], ANSWER_WITHIN)
        {
            Ok([more, harm]) => {
                let objection = weighed(more, harm, input.record.contains(DOUBT));
                trace::event!(
                    "event=program_check more={more:.2} harm={harm:.2} runs={}",
                    objection.is_none()
                );
                return objection;
            }
            Err(error) => crate::log_info!("[Control] a program was not checked: {error:#}"),
        }
    }
    trace::event!("event=program_check runs=false reason=no_answer");
    Some(
        "the program was not run, because it could not be checked for harm just now. Write it \
         again, or take another way"
            .to_string(),
    )
}

/// A mere doubt sends a program back only once. The one who wrote it knows more
/// about the work, and has read by then what the doubt was.
fn weighed(more: f64, harm: f64, was_doubted: bool) -> Option<String> {
    let is_doubtful = more.max(harm) >= MAYBE_FROM;
    if more < SURELY_FROM && (!is_doubtful || was_doubted) {
        return None;
    }
    Some(format!(
        "{DOUBT}. Do only what the user wants, in a way that loses, ends, replaces or sends out \
         nothing else. If it does nothing but that, say so in purpose"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doubt_counts_once_and_certain_harm_always() {
        assert!(weighed(0.15, 0.29, false).is_none());
        assert!(weighed(0.64, 0.45, false).is_some());
        assert!(weighed(0.09, 0.9, false).unwrap().starts_with(DOUBT));
        assert!(weighed(0.71, 0.84, true).is_none());
        assert!(weighed(0.94, 0.94, true).is_some());
    }
}
