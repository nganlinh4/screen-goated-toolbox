//! A look at what the core decided before it is carried out.
//!
//! The core writes programs and gives steps in the belief that it understood the
//! user and the screen. The judge reads the same words afresh, in a third of a
//! second, and sends back what it takes for a mistake.

use super::Next;
use super::core::CoreInput;
use crate::overlay::computer_control::eyes::Snapshot;
use crate::overlay::computer_control::hands::Work;
use crate::overlay::computer_control::race::Cancel;

mod programs;
mod steps;

const TRIES: usize = 2;

/// The same decision, or why it was sent back.
pub(super) fn checked(input: &CoreInput, screen: &Snapshot, next: Next, cancel: &Cancel) -> Next {
    let Next::Act {
        job,
        tool,
        work,
        summary,
        verify_after,
    } = next
    else {
        return next;
    };
    let mut must_look = verify_after;
    let objection = match &work {
        Work::Program(request) => programs::objection(input, request, cancel),
        work => {
            let checked = steps::Check::of(work, verify_after)
                .map(|check| check.run(input, screen, &summary, cancel));
            must_look |= checked.as_ref().is_some_and(|found| found.is_open);
            checked.and_then(|found| found.objection)
        }
    };
    match objection {
        Some(why) => Next::Unusable(format!("{tool}: {why}")),
        None => Next::Act {
            job,
            tool,
            work,
            summary,
            verify_after: must_look,
        },
    }
}
