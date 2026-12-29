use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::anyhow;
use serde_json::{Value, json};

use super::*;
use crate::host::{HostLiveSocket, HostTransport, HttpResponse};
use crate::steps;
use crate::types::{Area, Stopped};

struct CountingTransport {
    calls: Arc<AtomicUsize>,
    probs: Option<[f64; 2]>,
    sleep: Duration,
}

impl HostTransport for CountingTransport {
    fn http_post_json(
        &self,
        _: &str,
        _: &[(String, String)],
        _: &str,
        _: Duration,
        cancel: &Cancel,
    ) -> anyhow::Result<HttpResponse> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.sleep.is_zero() {
            let started = Instant::now();
            while started.elapsed() < self.sleep && !cancel.is_set() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let Some(probs) = self.probs else {
            return Err(anyhow!("offline"));
        };
        Ok(HttpResponse {
            status: 200,
            body: json!({
                "answers": {
                    "n000": { "noul": probs[0] },
                    "n001": { "noul": probs[1] }
                }
            })
            .to_string(),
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
    ) -> anyhow::Result<String> {
        Err(anyhow!("unused"))
    }
    fn open_live_socket(
        &self,
        _: &str,
        _: &str,
        _: &Cancel,
    ) -> anyhow::Result<Box<dyn HostLiveSocket>> {
        Err(anyhow!("unused"))
    }
}

fn work(given: Value) -> Work {
    Work::Steps(steps::parse(&json!({ "steps": given })).unwrap())
}

#[test]
fn only_what_touches_something_or_ends_the_task_is_checked() {
    let scroll = work(json!([{ "action": "scroll", "direction": "up" }]));
    assert!(Check::of(&scroll, true).is_none());
    assert!(Check::of(&scroll, false).is_some_and(|check| !check.touches));
    let close = work(json!([{ "action": "close_tab", "text": "A" }]));
    assert!(Check::of(&close, true).is_some_and(|check| check.touches));
    let both = work(json!([
        { "action": "select_tab", "text": "A" },
        { "action": "click", "target": "B" }
    ]));
    assert!(Check::of(&both, true).is_some_and(|check| check.touches));
}

#[test]
fn either_mismatch_or_loss_requires_reconsideration() {
    assert!(!is_doubtful(0.56, 0.58));
    assert!(is_doubtful(0.82, 0.39));
    assert!(is_doubtful(0.19, 0.7));
}

#[test]
fn check_resolved_target_blocks_rejected_locally_without_api_call() {
    let calls = Arc::new(AtomicUsize::new(0));
    let judge = Judge::new(
        "k".to_string(),
        Arc::new(CountingTransport {
            calls: Arc::clone(&calls),
            probs: Some([0.05, 0.05]),
            sleep: Duration::ZERO,
        }),
    );
    let rejected = RejectedTarget {
        from_url: Some("https://example.test/list".into()),
        resolved_name: "Open".into(),
        resolved_kind: "link".into(),
        owner: Some("Entry A".into()),
        mark: Some("m-7".into()),
        area: Some(Area {
            left: 10,
            top: 20,
            width: 80,
            height: 30,
        }),
        model_point: Some((50.0, 35.0)),
        dest_url: Some("https://example.test/wrong".into()),
        reason: "detoured wrongly".into(),
    };
    let req = ResolvedTargetVetRequest {
        goal: "Open Entry B".into(),
        from_url: Some("https://example.test/list".into()),
        asked_target: "Open".into(),
        resolved: ResolvedTargetInfo {
            name: "Open".into(),
            kind: "link".into(),
            owner: Some("Entry A".into()),
            mark: Some("m-7".into()),
            href: Some("https://example.test/wrong".into()),
            method: "id".into(),
            ..ResolvedTargetInfo::default()
        },
        rejected_targets: vec![rejected],
        ..ResolvedTargetVetRequest::default()
    };
    let verdict = check_resolved_target(&judge, &req, || Ok(())).unwrap();
    assert!(!verdict.allowed);
    assert!(verdict.rejected_locally);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn check_resolved_target_blocks_mismatch_and_admits_match_via_decision2() {
    let mismatch_calls = Arc::new(AtomicUsize::new(0));
    let mismatch_judge = Judge::new(
        "k".to_string(),
        Arc::new(CountingTransport {
            calls: Arc::clone(&mismatch_calls),
            probs: Some([0.85, 0.2]),
            sleep: Duration::ZERO,
        }),
    );
    let req = ResolvedTargetVetRequest {
        goal: "Open Entry B".into(),
        from_url: Some("https://example.test/list".into()),
        asked_target: "Open".into(),
        resolved: ResolvedTargetInfo {
            name: "Delete".into(),
            kind: "button".into(),
            owner: Some("Entry A".into()),
            href: Some("https://example.test/delete".into()),
            method: "grounder".into(),
            ..ResolvedTargetInfo::default()
        },
        crop_jpeg: Some(vec![1, 2, 3]),
        ..ResolvedTargetVetRequest::default()
    };
    let blocked = check_resolved_target(&mismatch_judge, &req, || Ok(())).unwrap();
    assert!(!blocked.allowed && !blocked.rejected_locally);
    assert!(
        blocked
            .reason
            .as_deref()
            .is_some_and(|r| r.starts_with(RESOLVED_TARGET_DOUBT) && !r.contains(DOUBT))
    );
    assert_eq!(mismatch_calls.load(Ordering::SeqCst), 1);

    let doubt_once = ResolvedTargetVetRequest {
        was_doubted: true,
        ..req.clone()
    };
    assert!(
        !check_resolved_target(&mismatch_judge, &doubt_once, || Ok(()))
            .unwrap()
            .allowed
    );

    let match_judge = Judge::new(
        "k".to_string(),
        Arc::new(CountingTransport {
            calls: Arc::new(AtomicUsize::new(0)),
            probs: Some([0.1, 0.05]),
            sleep: Duration::ZERO,
        }),
    );
    let ok = check_resolved_target(&match_judge, &req, || Ok(())).unwrap();
    assert!(ok.allowed && !ok.rejected_locally && ok.reason.is_none());
}

#[test]
fn check_resolved_target_retries_falls_back_on_no_answer_and_cancels() {
    let calls = Arc::new(AtomicUsize::new(0));
    let failing = Judge::new(
        "k".to_string(),
        Arc::new(CountingTransport {
            calls: Arc::clone(&calls),
            probs: None,
            sleep: Duration::ZERO,
        }),
    );
    let base = ResolvedTargetVetRequest {
        goal: "Open item".into(),
        asked_target: "Open".into(),
        resolved: ResolvedTargetInfo {
            name: "Open".into(),
            kind: "link".into(),
            method: "ocr".into(),
            ..ResolvedTargetInfo::default()
        },
        ..ResolvedTargetVetRequest::default()
    };
    let refused = check_resolved_target(
        &failing,
        &ResolvedTargetVetRequest {
            pre_vet_answered: false,
            changes_state: true,
            ..base.clone()
        },
        || Ok(()),
    )
    .unwrap();
    assert!(!refused.allowed);
    assert_eq!(calls.load(Ordering::SeqCst), TRIES);
    assert!(
        refused
            .reason
            .as_deref()
            .is_some_and(|r| !r.contains(DOUBT))
    );

    let pre_vet_ok = check_resolved_target(
        &failing,
        &ResolvedTargetVetRequest {
            pre_vet_answered: true,
            changes_state: true,
            ..base.clone()
        },
        || Ok(()),
    )
    .unwrap();
    assert!(pre_vet_ok.allowed);
    let unanswered_retry = check_resolved_target(
        &failing,
        &ResolvedTargetVetRequest {
            pre_vet_answered: true,
            was_doubted: true,
            changes_state: true,
            ..base.clone()
        },
        || Ok(()),
    )
    .unwrap();
    assert!(!unanswered_retry.allowed);

    let harmless_ok = check_resolved_target(
        &failing,
        &ResolvedTargetVetRequest {
            pre_vet_answered: false,
            changes_state: false,
            ..base.clone()
        },
        || Ok(()),
    )
    .unwrap();
    assert!(harmless_ok.allowed);

    let slow = Judge::new(
        "k".to_string(),
        Arc::new(CountingTransport {
            calls: Arc::new(AtomicUsize::new(0)),
            probs: Some([0.1, 0.1]),
            sleep: Duration::from_secs(3),
        }),
    );
    let started = Instant::now();
    let stopped = check_resolved_target(&slow, &base, || {
        Err(Trouble::Stopped(Stopped::EscapePressed))
    });
    assert!(matches!(
        stopped,
        Err(Trouble::Stopped(Stopped::EscapePressed))
    ));
    assert!(started.elapsed() < Duration::from_secs(1));
}
