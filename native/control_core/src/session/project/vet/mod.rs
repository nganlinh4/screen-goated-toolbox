//! A look at what the core decided before it is carried out.
//!
//! The core writes programs and gives steps in the belief that it understood the
//! user and the screen. The judge reads the same words afresh, in a third of a
//! second, and sends back what it takes for a mistake.

pub mod programs;
pub mod steps;

use super::Next;
use super::core::CoreInput;
use crate::host::Cancel;
use crate::types::{Snapshot, Work};

pub use steps::{ResolvedTargetVerdict, ResolvedTargetVetRequest, check_resolved_target};

pub(crate) const TRIES: usize = 2;

/// Outcome of pre-dispatch vetting carried onto the queued [`crate::types::Job`].
pub(crate) struct Vetted {
    pub next: Next,
    pub pre_vet_answered: bool,
    pub changes_state: bool,
}

/// The same decision, or why it was sent back.
pub(crate) fn checked(input: &CoreInput, screen: &Snapshot, next: Next, cancel: &Cancel) -> Vetted {
    let Next::Act {
        job,
        tool,
        work,
        summary,
        verify_after,
    } = next
    else {
        return Vetted {
            next,
            pre_vet_answered: false,
            changes_state: false,
        };
    };
    let mut must_look = verify_after;
    let mut pre_vet_answered = false;
    let mut changes_state = false;
    let objection = match &work {
        Work::Program(request) => programs::objection(input, request, cancel),
        work => {
            let check = steps::Check::of(work, verify_after);
            changes_state = check.as_ref().is_some_and(steps::Check::touches);
            let checked = check.map(|check| check.run(input, screen, &summary, cancel));
            pre_vet_answered = checked.as_ref().is_some_and(|found| found.answered);
            must_look |= checked.as_ref().is_some_and(|found| found.is_open);
            checked.and_then(|found| found.objection)
        }
    };
    let next = match objection {
        Some(why) => Next::Unusable(format!("{tool}: {why}")),
        None => Next::Act {
            job,
            tool,
            work,
            summary,
            verify_after: must_look,
        },
    };
    Vetted {
        next,
        pre_vet_answered,
        changes_state,
    }
}
