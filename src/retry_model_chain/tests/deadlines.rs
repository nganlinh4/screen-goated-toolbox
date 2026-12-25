use super::super::{
    INTERACTIVE_ATTEMPT_LATENCY_MULTIPLIER, INTERACTIVE_CONNECT_TIMEOUT_MS,
    INTERACTIVE_DEFAULT_LATENCY_MS, INTERACTIVE_FIRST_TOKEN_LATENCY_MULTIPLIER,
    INTERACTIVE_REQUEST_BYTES_PER_SECOND, INTERACTIVE_RESPONSE_START_LATENCY_MULTIPLIER,
    INTERACTIVE_SEND_BASE_MS, InteractiveRequestWorkload, MAX_INTERACTIVE_ATTEMPT_TIMEOUT_MS,
    MAX_INTERACTIVE_FIRST_TOKEN_MS, MAX_INTERACTIVE_REQUEST_ALLOWANCE_MS,
    MAX_INTERACTIVE_RESPONSE_START_MS, MAX_INTERACTIVE_SEND_TIMEOUT_MS,
    MIN_INTERACTIVE_ATTEMPT_TIMEOUT_MS, MIN_INTERACTIVE_FIRST_TOKEN_MS,
    MIN_INTERACTIVE_RESPONSE_START_MS, WEB_SEARCH_ALLOWANCE_MS, interactive_request_timeouts,
    request_timeouts_from_latency,
};
use crate::config::Config;
use std::time::Duration;

#[test]
fn response_workload_extends_generation_budget_but_remains_bounded() {
    let config = Config::default();
    let small =
        interactive_request_timeouts("missing", &config, InteractiveRequestWorkload::default());
    let large = interactive_request_timeouts(
        "missing",
        &config,
        InteractiveRequestWorkload {
            expected_response_bytes: 8192,
            ..Default::default()
        },
    );
    assert!(large.response_start > small.response_start);
    assert!(large.total > small.total);
    let huge = interactive_request_timeouts(
        "missing",
        &config,
        InteractiveRequestWorkload {
            expected_response_bytes: u64::MAX,
            ..Default::default()
        },
    );
    assert_eq!(
        huge.total,
        Duration::from_millis(MAX_INTERACTIVE_ATTEMPT_TIMEOUT_MS)
    );
    assert!(huge.response_start <= huge.total);
    assert!(huge.first_token <= huge.total);
}

#[test]
fn a_web_search_gets_time_before_the_first_word() {
    let config = Config::default();
    let model = crate::model_config::PRESET_SEARCH_MODEL_ID;
    let timeouts = |searches_web| {
        let workload = InteractiveRequestWorkload {
            searches_web,
            ..Default::default()
        };
        interactive_request_timeouts(model, &config, workload)
    };
    let (plain, searching) = (timeouts(false), timeouts(true));
    let allowance = Duration::from_millis(WEB_SEARCH_ALLOWANCE_MS);
    assert_eq!(searching.first_token, plain.first_token + allowance);
    assert_eq!(searching.response_start, plain.response_start + allowance);
    assert_eq!(searching.total, plain.total + allowance);
    assert_eq!(searching.connect, plain.connect);
}

#[test]
fn interactive_timeouts_use_benchmark_latency_and_bounded_workload_allowance() {
    let fast = request_timeouts_from_latency(1_195, 4_487);
    assert_eq!(fast.response_start, Duration::from_millis(3_603));
    assert_eq!(fast.first_token, Duration::from_secs(3));
    assert_eq!(fast.total, Duration::from_secs(5));

    let slow = request_timeouts_from_latency(1_788, 4_487);
    assert_eq!(slow.response_start, Duration::from_millis(5_382));
    assert_eq!(slow.first_token, Duration::from_millis(3_576));
    assert_eq!(slow.total, Duration::from_millis(7_170));

    let bounded = request_timeouts_from_latency(u64::MAX, u64::MAX);
    assert_eq!(bounded.response_start, Duration::from_secs(15));
    assert_eq!(bounded.first_token, Duration::from_secs(8));
    assert_eq!(bounded.total, Duration::from_secs(30));
}

#[test]
fn interactive_deadline_constants_match_mobile_parity_fixture() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../parity-fixtures/preset-system/retry-runtime.json"
    ))
    .unwrap();
    let deadlines = &fixture["interactive_deadlines"];
    assert_eq!(
        deadlines["default_latency_ms"],
        INTERACTIVE_DEFAULT_LATENCY_MS
    );
    assert_eq!(
        deadlines["request_bytes_per_allowance_second"],
        INTERACTIVE_REQUEST_BYTES_PER_SECOND
    );
    assert_eq!(
        deadlines["maximum_request_allowance_ms"],
        MAX_INTERACTIVE_REQUEST_ALLOWANCE_MS
    );
    assert_eq!(
        deadlines["connect_timeout_ms"],
        INTERACTIVE_CONNECT_TIMEOUT_MS
    );
    assert_eq!(deadlines["send_base_timeout_ms"], INTERACTIVE_SEND_BASE_MS);
    assert_eq!(
        deadlines["web_search_allowance_ms"],
        WEB_SEARCH_ALLOWANCE_MS
    );
    assert_eq!(
        deadlines["maximum_send_timeout_ms"],
        MAX_INTERACTIVE_SEND_TIMEOUT_MS
    );
    assert_eq!(
        deadlines["response_start_latency_multiplier"],
        INTERACTIVE_RESPONSE_START_LATENCY_MULTIPLIER
    );
    assert_eq!(
        deadlines["first_token_latency_multiplier"],
        INTERACTIVE_FIRST_TOKEN_LATENCY_MULTIPLIER
    );
    assert_eq!(
        deadlines["attempt_latency_multiplier"],
        INTERACTIVE_ATTEMPT_LATENCY_MULTIPLIER
    );
    assert_eq!(
        deadlines["minimum_response_start_timeout_ms"],
        MIN_INTERACTIVE_RESPONSE_START_MS
    );
    assert_eq!(
        deadlines["maximum_response_start_timeout_ms"],
        MAX_INTERACTIVE_RESPONSE_START_MS
    );
    assert_eq!(
        deadlines["minimum_first_token_timeout_ms"],
        MIN_INTERACTIVE_FIRST_TOKEN_MS
    );
    assert_eq!(
        deadlines["maximum_first_token_timeout_ms"],
        MAX_INTERACTIVE_FIRST_TOKEN_MS
    );
    assert_eq!(
        deadlines["minimum_attempt_timeout_ms"],
        MIN_INTERACTIVE_ATTEMPT_TIMEOUT_MS
    );
    assert_eq!(
        deadlines["maximum_attempt_timeout_ms"],
        MAX_INTERACTIVE_ATTEMPT_TIMEOUT_MS
    );
    assert!(deadlines["dispatch_attempt_cap"].is_null());
    assert_eq!(
        deadlines["chain_budget_mode"],
        "fresh_initial_budget_per_dispatched_attempt"
    );
    assert_eq!(
        deadlines["streaming_deadline_ends_on"],
        "first_nonempty_output_token"
    );
    assert_eq!(
        deadlines["headers_keepalives_and_thinking_satisfy_deadline"],
        false
    );
    assert!(deadlines["streaming_post_first_token_timeout_ms"].is_null());
    assert_eq!(
        deadlines["chain_traversal"],
        "until_success_cancellation_terminal_error_or_exhaustion"
    );
    assert_eq!(
        deadlines["provider_blocking_transport_phases"],
        serde_json::json!(["dns", "tls", "connect", "send"])
    );
    assert_eq!(
        deadlines["model_scoped_timeout_phases"],
        serde_json::json!(["response_start", "first_token", "attempt"])
    );
}

#[test]
fn every_interactive_request_receives_a_bounded_initial_budget() {
    let config = Config::default();
    let model = "groq-qwen-3-8-27b-vision";
    let latency_ms = crate::model_config::get_model_by_id_with_custom(model, &[])
        .and_then(|model| model.typical_latency_ms)
        .expect("built-in vision model has measured latency");
    let timeouts =
        interactive_request_timeouts(model, &config, InteractiveRequestWorkload::default());
    assert_eq!(
        timeouts.total,
        request_timeouts_from_latency(u64::from(latency_ms), 0).total
    );
}
