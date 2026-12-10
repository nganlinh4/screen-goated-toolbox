use super::*;
use std::sync::atomic::AtomicBool;

fn pending(id: &str, token: &Arc<AtomicBool>) -> Pending {
    Pending {
        id: Some(id.into()),
        cancel: Some(token.clone()),
        ..Pending::default()
    }
}

#[test]
fn only_matching_job_and_token_discharge_trusted_no_dispatch() {
    let token = Arc::new(AtomicBool::new(false));
    let other = Arc::new(AtomicBool::new(false));
    let mut obligation = Reconciliation::default();
    assert!(!obligation.require_pending(&pending("one", &token)));
    assert!(obligation.settle("other", &token, true, false).is_none());
    assert!(obligation.settle("one", &other, true, false).is_none());
    assert!(obligation.required());
    assert!(obligation.settle("one", &token, true, false).is_some());
    assert!(!obligation.required());
}

#[test]
fn unknown_and_multiple_sources_cannot_be_cleared_by_an_old_receipt() {
    let first = Arc::new(AtomicBool::new(false));
    let second = Arc::new(AtomicBool::new(false));
    let mut obligation = Reconciliation::default();
    obligation.require_pending(&pending("one", &first));
    assert!(obligation.require_pending(&pending("two", &second)));
    assert!(obligation.unresolved());
    assert!(obligation.settle("one", &first, true, false).is_none());
    assert!(obligation.required());
}

#[test]
fn accepted_no_dispatch_waits_for_external_quiescence() {
    let token = Arc::new(AtomicBool::new(false));
    let mut obligation = Reconciliation::default();
    obligation.require_pending(&pending("one", &token));
    assert!(obligation.settle("one", &token, true, true).is_none());
    assert!(obligation.discharge_if_quiet(true).is_none());
    assert!(obligation.discharge_if_quiet(false).is_some());
    assert!(!obligation.required());
}

#[test]
fn dispatched_or_unowned_work_stays_unresolved() {
    let token = Arc::new(AtomicBool::new(false));
    let mut obligation = Reconciliation::default();
    obligation.require_pending(&pending("one", &token));
    assert!(obligation.settle("one", &token, false, false).is_none());
    assert!(obligation.unresolved());
    assert!(obligation.settle("one", &token, true, false).is_none());
    let mut unowned = Reconciliation::default();
    assert!(unowned.require_pending(&Pending::default()));
    assert!(unowned.unresolved());
}

fn unresolved() -> Reconciliation {
    let mut obligation = Reconciliation::default();
    assert!(obligation.require_unknown());
    obligation
}

fn identity(id: &str, token: &Arc<AtomicBool>) -> Option<JobIdentity> {
    JobIdentity::from_pending(&pending(id, token))
}

#[test]
fn unresolved_effect_lifts_only_after_notice_then_delivered_fresh_read() {
    let token = Arc::new(AtomicBool::new(false));
    let mut obligation = unresolved();

    obligation.admit(identity("early", &token), "observe", false);
    assert!(!obligation.reconcile("early", &token, true, false));
    obligation.record_notice_delivered();
    obligation.admit(identity("unsent", &token), "observe", false);
    assert!(!obligation.reconcile("unsent", &token, true, false));

    obligation.record_notice_queued();
    obligation.record_notice_delivered();
    for tool in ["search_memory", "future_tool", "done"] {
        obligation.admit(identity(tool, &token), tool, false);
        assert!(!obligation.reconcile(tool, &token, true, false), "{tool}");
    }
    obligation.admit(identity("read", &token), "observe", false);
    assert!(!obligation.reconcile("other", &token, true, false));
    assert!(!obligation.reconcile("read", &token, false, false));
    assert!(!obligation.reconcile("read", &token, true, false));
    assert!(obligation.unresolved());

    obligation.admit(identity("read-again", &token), "read_text_file", false);
    assert!(obligation.reconcile("read-again", &token, true, false));
    assert!(!obligation.required());
}

#[test]
fn new_uncertainty_or_unsettled_browser_cannot_be_reconciled_by_an_older_read() {
    let token = Arc::new(AtomicBool::new(false));
    let mut obligation = unresolved();
    obligation.record_notice_queued();
    obligation.record_notice_delivered();
    obligation.admit(identity("read", &token), "observe", false);
    assert!(!obligation.require_unknown());
    assert!(!obligation.reconcile("read", &token, true, false));

    obligation.record_notice_queued();
    obligation.record_notice_delivered();
    obligation.admit(identity("during-browser-effect", &token), "observe", true);
    assert!(!obligation.reconcile("during-browser-effect", &token, true, false));
    obligation.admit(identity("settling-at-delivery", &token), "observe", false);
    assert!(!obligation.reconcile("settling-at-delivery", &token, true, true));
    assert!(obligation.unresolved());
}
