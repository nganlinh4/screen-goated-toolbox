//! Conservative ownership of interrupted effects until a trusted receipt settles
//! them or, for an unresolved effect, a fresh read of current state reaches the model.
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::super::{telemetry, turn_policy};
use super::reader::{Pending, Reader};

#[derive(Clone, Debug)]
pub(super) struct JobIdentity {
    id: String,
    cancel: Arc<AtomicBool>,
}

impl JobIdentity {
    pub(super) fn from_pending(pending: &Pending) -> Option<Self> {
        Some(Self {
            id: pending.id.clone()?,
            cancel: pending.cancel.clone()?,
        })
    }
    pub(super) fn matches(&self, id: &str, cancel: &Arc<AtomicBool>) -> bool {
        self.id == id && Arc::ptr_eq(&self.cancel, cancel)
    }
    pub(super) fn same(&self, other: &Self) -> bool {
        self.matches(&other.id, &other.cancel)
    }
}

#[derive(Default)]
pub(super) enum Reconciliation {
    #[default]
    Clear,
    Pending {
        owner: JobIdentity,
        proven_no_effect: bool,
    },
    /// The interrupted effect may have happened and stays possible: no later
    /// evidence proves it did not. Mutation and completion resume only after
    /// the model was told and then received a fresh read of current state.
    Unknown(FreshObservation),
}

/// Evidence sequence that discharges an unresolved effect: the blocking notice
/// reaches the model, and only afterwards a current-state read is admitted and
/// its successful result delivered.
#[derive(Clone, Debug, Default)]
pub(super) enum FreshObservation {
    #[default]
    NoticeOwed,
    NoticeQueued,
    NoticeDelivered,
    Admitted(JobIdentity),
}

impl Reconciliation {
    pub(super) fn required(&self) -> bool {
        !matches!(self, Self::Clear)
    }
    pub(super) fn unresolved(&self) -> bool {
        matches!(self, Self::Unknown(_))
    }

    pub(super) fn record_notice_queued(&mut self) {
        if let Self::Unknown(progress @ FreshObservation::NoticeOwed) = self {
            *progress = FreshObservation::NoticeQueued;
        }
    }

    pub(super) fn record_notice_delivered(&mut self) {
        if let Self::Unknown(progress @ FreshObservation::NoticeQueued) = self {
            *progress = FreshObservation::NoticeDelivered;
        }
    }

    /// Bind the admitted job as the reconciling read only when it observes
    /// current state, the notice already reached the model, and no browser
    /// effect is still settling. Any other admitted job unbinds an older read.
    pub(super) fn admit(&mut self, job: Option<JobIdentity>, tool: &str, browser_unsettled: bool) {
        let Self::Unknown(
            progress @ (FreshObservation::NoticeDelivered | FreshObservation::Admitted(_)),
        ) = self
        else {
            return;
        };
        *progress = match job {
            Some(job) if turn_policy::observes_current_state(tool) && !browser_unsettled => {
                FreshObservation::Admitted(job)
            }
            _ => FreshObservation::NoticeDelivered,
        };
    }

    /// Returns true when the admitted read's successful delivery discharged the
    /// obligation. The earlier effect remains unverified; only the block lifts.
    pub(super) fn reconcile(
        &mut self,
        id: &str,
        cancel: &Arc<AtomicBool>,
        delivered_ok: bool,
        browser_unsettled: bool,
    ) -> bool {
        let Self::Unknown(progress @ FreshObservation::Admitted(_)) = self else {
            return false;
        };
        if !matches!(progress, FreshObservation::Admitted(read) if read.matches(id, cancel)) {
            return false;
        }
        if delivered_ok && !browser_unsettled {
            *self = Self::Clear;
            return true;
        }
        *progress = FreshObservation::NoticeDelivered;
        false
    }

    /// Returns true if this introduces an unresolvable obligation.
    pub(super) fn require_pending(&mut self, pending: &Pending) -> bool {
        let Some(identity) = JobIdentity::from_pending(pending) else {
            return self.require_unknown();
        };
        match self {
            Self::Clear => {
                *self = Self::Pending {
                    owner: identity,
                    proven_no_effect: false,
                };
                false
            }
            Self::Pending { owner: current, .. } if current.same(&identity) => false,
            _ => self.require_unknown(),
        }
    }

    /// Every new uncertain effect restarts the evidence sequence, so a notice
    /// or read about an older effect cannot discharge it.
    pub(super) fn require_unknown(&mut self) -> bool {
        let changed = !self.unresolved();
        *self = Self::Unknown(FreshObservation::NoticeOwed);
        changed
    }

    /// The marker covers the requested dispatch, not unrelated turn cleanup.
    /// `no_effect` is true only when the job never dispatched or its host
    /// receipt proves the dispatch had no effect.
    pub(super) fn settle(
        &mut self,
        id: &str,
        cancel: &Arc<AtomicBool>,
        no_effect: bool,
        browser_unsettled: bool,
    ) -> Option<JobIdentity> {
        let Self::Pending {
            owner,
            proven_no_effect,
        } = self
        else {
            return None;
        };
        if !owner.matches(id, cancel) {
            return None;
        }
        if !no_effect {
            self.require_unknown();
            return None;
        }
        *proven_no_effect = true;
        self.discharge_if_quiet(browser_unsettled)
    }

    pub(super) fn discharge_if_quiet(&mut self, browser_unsettled: bool) -> Option<JobIdentity> {
        if browser_unsettled {
            return None;
        }
        let Self::Pending {
            owner,
            proven_no_effect: true,
        } = self
        else {
            return None;
        };
        let owner = owner.clone();
        *self = Self::Clear;
        Some(owner)
    }
}

/// Model-facing marker on the block that tells the model an earlier effect is
/// unresolved; its delivery starts the fresh-observation sequence.
pub(super) const FRESH_OBSERVATION_REQUIRED: &str = "fresh_current_state_observation";

pub(super) fn is_observation_notice(response: &serde_json::Value) -> bool {
    response
        .get("required_evidence")
        .and_then(serde_json::Value::as_str)
        == Some(FRESH_OBSERVATION_REQUIRED)
}

pub(super) fn warn_unresolved() {
    super::overlay::push_log("[warn] The earlier action may have taken effect. Further changes wait until current state is observed again.".to_string());
    super::super::failure_notice::action_uncertain();
}

pub(super) fn discharge_if_quiet(state: &mut Reader, browser_unsettled: bool) {
    if let Some(owner) = state.reconciliation.discharge_if_quiet(browser_unsettled) {
        state.turn_outcomes.clear_interruption_for(&owner);
    }
}

pub(super) fn admit_job(state: &mut Reader, tool: &str) {
    let job = JobIdentity::from_pending(&state.pending);
    state
        .reconciliation
        .admit(job, tool, super::super::browser::effect_unsettled());
}

/// Lift the block after a fresh read. The outcome ledger keeps the interrupted
/// entry: the read informs the model, it does not prove the effect absent.
pub(super) fn reconcile_after_observation(
    state: &mut Reader,
    id: &str,
    cancel: &Arc<AtomicBool>,
    tool: &str,
    delivered_ok: bool,
) {
    if state.reconciliation.reconcile(
        id,
        cancel,
        delivered_ok,
        super::super::browser::effect_unsettled(),
    ) {
        telemetry::event(
            "interrupted_effect_reconciled",
            "runtime",
            telemetry::Privacy::Safe,
            serde_json::json!({
                "tool": tool,
                "basis": "fresh_observation_delivered",
            }),
        );
    }
}

#[cfg(test)]
#[path = "reconciliation_tests.rs"]
mod tests;
