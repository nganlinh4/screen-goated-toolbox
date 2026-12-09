use super::*;

#[test]
fn reconnect_setup_keeps_recent_conversation_without_creating_a_turn() {
    let state = Reader {
        history: vec![
            "User: earlier subject".to_string(),
            "Assistant: earlier answer".to_string(),
            "User: latest follow-up".to_string(),
        ],
        ..Reader::default()
    };
    let context = reconnect_setup_context(&state);
    assert!(context.contains("earlier subject"));
    assert!(context.ends_with("User: latest follow-up"));
    assert!(context.chars().count() <= 6000);
}

#[test]
fn one_large_entry_cannot_evict_the_prior_turn_context() {
    let state = Reader {
        history: vec![
            "User: current subject and constraints".to_string(),
            format!("Assistant: {}", "x".repeat(10_000)),
        ],
        ..Reader::default()
    };
    let context = reconnect_setup_context(&state);
    assert!(context.contains("current subject and constraints"));
    assert!(context.chars().count() <= 6000);
}

#[test]
fn reconnect_context_keeps_only_goal_and_structural_outcomes() {
    let mut state = Reader {
        last_cmd: "current committed task".into(),
        history: vec![
            "User: old task".into(),
            "Assistant: misleading old narration".into(),
            "User: current committed task".into(),
            "Observed (future_reader): current evidence".into(),
            "Assistant: untrusted draft".into(),
        ],
        turn_tools: vec!["received_but_not_delivered".into()],
        ..Reader::default()
    };
    state.turn_outcomes.record_delivered(
        "delivered_reader",
        &serde_json::json!({"ok": true, "content": "sensitive-result"}),
    );
    state.turn_outcomes.record_delivered(
        "failed_writer",
        &serde_json::json!({"ok": false, "error": "sensitive-error"}),
    );
    let context = active_reconnect_context(&state);
    assert!(context.contains("current committed task"));
    assert!(context.contains("delivered_reader=delivered_ok"));
    assert!(context.contains("failed_writer=delivered_failed"));
    assert!(!context.contains("received_but_not_delivered"));
    assert!(!context.contains("sensitive-result"));
    assert!(!context.contains("sensitive-error"));
    assert!(!context.contains("current evidence"));
    assert!(!context.contains("old task"));
    assert!(!context.contains("narration"));
    assert!(!context.contains("untrusted draft"));
}

#[test]
fn transport_replacement_records_uncertainty_and_cancels_pending_work() {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut state = Reader {
        pending: Pending {
            id: Some("pending-id".to_string()),
            tool: Some("future_operation".to_string()),
            turn_id: Some(1),
            cancelled: false,
            cancel: Some(cancel.clone()),
        },
        ..Reader::default()
    };

    assert!(cancel_pending_for_transport_replacement(&mut state));
    assert!(cancel.load(Ordering::SeqCst));
    assert!(cancel_pending_for_transport_replacement(&mut state));
    assert_eq!(state.pending.id.as_deref(), Some("pending-id"));
    assert_eq!(state.pending.tool.as_deref(), Some("future_operation"));
    assert!(state.reconciliation.required());
    let context = active_reconnect_context(&state);
    assert!(context.contains("future_operation=transport_interrupted_result_unknown"));
    assert!(context.contains("interrupted action is still settling"));
    assert!(!context.contains("completed"));
    assert_eq!(
        context
            .matches("future_operation=transport_interrupted_result_unknown")
            .count(),
        1
    );

    let mut already_cancelled = Reader {
        pending: Pending {
            id: Some("barge-in-id".to_string()),
            tool: Some("future_operation".to_string()),
            turn_id: Some(1),
            cancelled: true,
            cancel: Some(Arc::new(AtomicBool::new(true))),
        },
        ..Reader::default()
    };
    assert!(cancel_pending_for_transport_replacement(
        &mut already_cancelled
    ));
    assert!(already_cancelled.reconciliation.required());
    assert!(
        active_reconnect_context(&already_cancelled)
            .contains("transport_interrupted_result_unknown")
    );
}

fn quota_close() -> anyhow::Error {
    session::close_error(Some(&tungstenite::protocol::CloseFrame {
        code: tungstenite::protocol::frame::coding::CloseCode::Error,
        reason: "You exceeded your current quota, please check your plan and billing details. For more information on this error, head to: https://ai.google.dev/gemini-api/docs/rate-limits."
            .into(),
    }))
}

#[test]
fn complete_catalog_retry_is_bounded_to_two_identical_attempts() {
    let mut attempts = 0;
    let mut retry_notices = 0;
    let result = complete_catalog_with_one_retry(
        || {
            attempts += 1;
            Err::<(), _>(anyhow::anyhow!("connection reset {attempts}"))
        },
        |_| retry_notices += 1,
    );

    assert_eq!(attempts, 2);
    assert_eq!(retry_notices, 1);
    assert_eq!(result.unwrap_err().to_string(), "connection reset 2");
}

#[test]
fn complete_catalog_retry_recovers_without_a_third_attempt() {
    let mut attempts = 0;
    let result = complete_catalog_with_one_retry(
        || {
            attempts += 1;
            if attempts == 1 {
                anyhow::bail!("connection reset")
            }
            Ok(())
        },
        |_| {},
    );

    assert!(result.is_ok());
    assert_eq!(attempts, 2);
}

#[test]
fn reconnect_does_not_retry_a_quota_close() {
    let mut attempts = 0;
    let result = complete_catalog_with_one_retry(
        || {
            attempts += 1;
            Err::<(), _>(quota_close())
        },
        |_| panic!("a quota close cannot be retried"),
    );
    assert_eq!(attempts, 1);
    assert_eq!(
        crate::user_failure::UserFailure::from_error(&result.unwrap_err()).kind,
        crate::user_failure::FailureKind::QuotaExhausted
    );
}

#[test]
fn startup_quota_close_ends_after_one_attempt_with_its_own_cause() {
    let setup = serde_json::json!({"setup": {"tools": [{"googleSearch": {}}]}});
    let stop = AtomicBool::new(false);
    let mut attempts = 0;
    let error = initial_setup_with_one_retry(&setup, &stop, |_| {
        attempts += 1;
        Err::<(), _>(quota_close())
    })
    .unwrap_err();
    assert_eq!(attempts, 1);
    assert_eq!(
        session::failure_kind(&error),
        session::SessionFailureKind::Final
    );
    let failure = crate::user_failure::UserFailure::from_error(&error);
    assert_eq!(
        failure.kind,
        crate::user_failure::FailureKind::QuotaExhausted
    );
    assert_eq!(failure.text("en", None).0, "Gemini quota reached");
}

#[test]
fn startup_retry_preserves_the_exact_setup_and_recovers_once() {
    let setup = serde_json::json!({"setup": {"tools": [{"googleSearch": {}},
        {"functionDeclarations": [{"name": "future_tool"}]}]}});
    let stop = AtomicBool::new(false);
    let mut attempts = Vec::new();
    initial_setup_with_one_retry(&setup, &stop, |payload| {
        attempts.push(payload.clone());
        if attempts.len() == 1 {
            anyhow::bail!("connection reset during setup");
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(attempts, [setup.clone(), setup]);
}

#[test]
fn startup_retry_is_bounded_and_keeps_search_on_transient_setup_errors() {
    let setup = serde_json::json!({"setup": {"tools": [{"googleSearch": {}}]}});
    let stop = AtomicBool::new(false);
    let mut attempts = 0;
    let result = initial_setup_with_one_retry(&setup, &stop, |payload| {
        assert_eq!(payload, &setup);
        attempts += 1;
        Err::<(), _>(anyhow::anyhow!("connection reset {attempts}"))
    });
    assert_eq!(attempts, 2);
    assert_eq!(result.unwrap_err().to_string(), "connection reset 2");
}

#[test]
fn startup_credentials_or_stop_do_not_admit_another_attempt() {
    let setup = serde_json::json!({"setup": {"tools": [{"googleSearch": {}}]}});
    let stop = AtomicBool::new(false);
    let mut attempts = 0;
    assert!(
        initial_setup_with_one_retry(&setup, &stop, |_| {
            attempts += 1;
            Err::<(), _>(anyhow::anyhow!("INVALID_API_KEY:gemini"))
        })
        .is_err()
    );
    assert_eq!(attempts, 1);
    attempts = 0;
    let result = initial_setup_with_one_retry(&setup, &stop, |_| {
        attempts += 1;
        Err::<(), _>(anyhow::Error::new(session::SessionStopped).context("setup cancelled"))
    });
    assert_eq!(
        session::failure_kind(&result.unwrap_err()),
        session::SessionFailureKind::Stopped
    );
    assert_eq!(attempts, 1);
    attempts = 0;
    assert!(
        initial_setup_with_one_retry(&setup, &stop, |_| {
            attempts += 1;
            stop.store(true, Ordering::SeqCst);
            Err::<(), _>(anyhow::anyhow!("connection closed"))
        })
        .is_err()
    );
    assert_eq!(attempts, 1);
    assert!(
        initial_setup_with_one_retry(&setup, &stop, |_| -> anyhow::Result<()> {
            panic!("stopped setup attempted a connection")
        })
        .is_err()
    );
}

#[test]
fn cancellation_during_successful_setup_drops_the_unpublished_connection() {
    struct Connection(Arc<AtomicBool>);
    impl Drop for Connection {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let stop = AtomicBool::new(false);
    let dropped = Arc::new(AtomicBool::new(false));
    let result = initial_setup_with_one_retry(&serde_json::json!({}), &stop, |_| {
        stop.store(true, Ordering::SeqCst);
        Ok(Connection(Arc::clone(&dropped)))
    });
    assert!(result.is_err());
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn search_quota_refusal_retries_once_and_latches_only_on_success() {
    let mut disabled = false;
    let mut attempts = Vec::new();
    without_search_after_quota_refusal(
        true,
        "setup",
        || disabled = true,
        |search| {
            attempts.push(search);
            if search { Err(quota_close()) } else { Ok(()) }
        },
    )
    .unwrap();
    assert_eq!(attempts, [true, false]);
    assert!(disabled);
}

#[test]
fn failed_retry_without_search_does_not_latch_search_off() {
    let mut disabled = false;
    let mut attempts = Vec::new();
    let error = without_search_after_quota_refusal(
        true,
        "reconnect",
        || disabled = true,
        |search| {
            attempts.push(search);
            Err::<(), _>(quota_close())
        },
    )
    .unwrap_err();
    assert_eq!(attempts, [true, false]);
    assert!(!disabled);
    assert_eq!(
        crate::user_failure::UserFailure::from_error(&error).kind,
        crate::user_failure::FailureKind::QuotaExhausted
    );
}

#[test]
fn quota_refusal_without_search_ends_with_its_own_cause() {
    let mut attempts = 0;
    let error = without_search_after_quota_refusal(
        false,
        "setup",
        || panic!("search was already off"),
        |search| {
            assert!(!search);
            attempts += 1;
            Err::<(), _>(quota_close())
        },
    )
    .unwrap_err();
    assert_eq!(attempts, 1);
    assert_eq!(
        crate::user_failure::failure_kind(&error),
        crate::user_failure::FailureKind::QuotaExhausted
    );
}

#[test]
fn other_setup_failures_keep_search() {
    let mut attempts = 0;
    let result = without_search_after_quota_refusal(
        true,
        "setup",
        || panic!("only a quota refusal drops search"),
        |search| {
            assert!(search);
            attempts += 1;
            Err::<(), _>(anyhow::anyhow!("connection reset during setup"))
        },
    );
    assert!(result.is_err());
    assert_eq!(attempts, 1);
}

#[test]
fn search_disablement_is_scoped_per_api_key() {
    let key_a = "unit-test-search-quota-key-a";
    let key_b = "unit-test-search-quota-key-b";
    assert!(uia_task::live_search_enabled_for_key(key_a));
    assert!(uia_task::live_search_enabled_for_key(key_b));
    uia_task::disable_live_search_for_key(key_a);
    assert!(!uia_task::live_search_enabled_for_key(key_a));
    assert!(uia_task::live_search_enabled_for_key(key_b));
}
