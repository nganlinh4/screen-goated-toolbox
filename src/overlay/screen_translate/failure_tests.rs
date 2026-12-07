use super::*;
use crate::user_failure::ProviderError;

fn staged(raw: &str, stage: Stage) -> anyhow::Error {
    anyhow::anyhow!(raw.to_string()).context(stage)
}

fn assert_plain(notice: &Notice, raw: &str) {
    for text in [&notice.title, &notice.hint] {
        assert!(!text.contains(raw), "raw text shown: {text}");
        assert!(!text.contains('{'), "unfilled template: {text}");
    }
}

#[test]
fn each_step_is_named_in_plain_words_without_its_internal_error() {
    let cases = [
        (
            "start text detector worker 'C:\\x\\worker.exe'",
            Stage::ReaderStart,
            "The text reader couldn't start",
        ),
        (
            "incremental OCR timed out",
            Stage::Reading,
            "Couldn't read the text on screen",
        ),
        (
            "BitBlt failed",
            Stage::Capture,
            "Couldn't capture the screen",
        ),
        (
            "display layout changed; retry capture",
            Stage::LayoutChanged,
            "The screen layout changed",
        ),
        (
            "renderer mailbox failed",
            Stage::Display,
            "Couldn't show the translation",
        ),
    ];
    for (raw, stage, title) in cases {
        let shown = notice(&staged(raw, stage), "en");
        assert_eq!(shown.title, title, "{raw}");
        assert_eq!(shown.style, NotificationType::Error, "{raw}");
        assert_plain(&shown, raw);
    }
    let no_model = notice(&anyhow::Error::new(Stage::NoModel), "en");
    assert_eq!(no_model.title, "No translation model available");
}

#[test]
fn a_component_download_names_the_part_and_the_cause() {
    let offline = staged(
        "failed to lookup address information (os error 11001)",
        Stage::ComponentDownload("Text detector"),
    );
    let shown = notice(&offline, "en");
    assert_eq!(shown.title, "Failed to install Text detector");
    assert_eq!(shown.hint, "Check your internet connection.");

    let outage = staged(
        "download did not return a complete response (HTTP 503)",
        Stage::ComponentDownload("Text detector"),
    );
    assert_eq!(
        notice(&outage, "en").hint,
        "The service is down or overloaded. Try again later."
    );

    let disk = staged(
        "write part file: There is not enough space on the disk. (os error 112)",
        Stage::ComponentDownload("AI runtime"),
    );
    let disk = notice(&disk, "en");
    assert!(
        disk.hint.starts_with("Not enough disk space."),
        "{}",
        disk.hint
    );

    let damaged = staged("pinned digest mismatch", Stage::ComponentDownload("X"));
    assert!(
        notice(&damaged, "en")
            .hint
            .starts_with("Download was damaged")
    );
}

#[test]
fn a_busy_selection_is_a_notice_and_other_causes_stay_in_the_log() {
    let busy = notice(&anyhow::Error::new(Stage::SelectionBusy), "en");
    assert_eq!(busy.style, NotificationType::Info);
    assert_eq!(busy.title, "Another screen selection is open");

    let internal = notice(&anyhow::anyhow!("capture pipeline disconnected"), "en");
    assert_eq!(internal.title, "Translation failed");
    assert_plain(&internal, "capture pipeline disconnected");

    let provider = anyhow::Error::new(ProviderError {
        provider: Some("groq"),
        http_status: Some(429),
        message: "Rate limit reached for model".into(),
        ..ProviderError::default()
    });
    assert_eq!(notice(&provider, "en").title, "Groq is limiting requests");
}

#[test]
fn partial_results_report_the_count_and_main_cause_without_unit_ids() {
    let quota = UserFailure::from_text("Gemini API HTTP 429 RESOURCE_EXHAUSTED: quota exceeded")
        .at("google", Some("Flash"));
    let partial = partial_notice(2, 5, Some(&quota), "en");
    assert_eq!(partial.style, NotificationType::Info);
    assert_eq!(partial.title, "2 of 5 text parts weren't translated");
    assert!(
        partial.hint.starts_with("Gemini quota reached."),
        "{}",
        partial.hint
    );

    let unknown = partial_notice(1, 3, None, "en");
    assert_eq!(unknown.hint, "They keep their original text.");

    let missing = UserFailure::from_text("NO_API_KEY:groq").at("groq", Some("Llama"));
    let failed = partial_notice(3, 3, Some(&missing), "en");
    assert_eq!(failed.style, NotificationType::Error);
    assert!(failed.title.contains("Groq"), "{}", failed.title);

    let internal =
        UserFailure::from_text("translation response left 2 region(s) unresolved [0, 1]");
    let failed = partial_notice(2, 2, Some(&internal), "en");
    assert_eq!(failed.title, "Translation failed");
    assert_plain(&failed, "unresolved");

    for lang in ["en", "ko", "vi"] {
        for shown in [
            partial_notice(2, 5, Some(&quota), lang),
            partial_notice(1, 3, None, lang),
            notice(&staged("x", Stage::SavedDisplayMissing), lang),
            notice(&staged("x", Stage::EditorClosed), lang),
        ] {
            assert_plain(&shown, "region(s)");
            assert!(!shown.title.is_empty() && !shown.hint.is_empty(), "{lang}");
        }
    }
}

#[test]
fn a_session_hears_each_cause_once() {
    let notices = OncePerCause::default();
    assert!(notices.first(FailureKind::QuotaExhausted));
    assert!(!notices.first(FailureKind::QuotaExhausted));
    assert!(notices.first(FailureKind::MissingKey));
}
