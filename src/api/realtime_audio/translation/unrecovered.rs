//! A current request that no provider translated: which cause the user
//! hears, once per cause per session.
//!
//! ```text
//!  selected route (whole LLM chain) ─ cause ─┐
//!                                           ├─► most actionable ─► first of its kind? ─► badge
//!  alternate route ──────────────────cause ─┘
//! ```
//!
//! A route that answers, even with a patch the state rejects, leaves nothing
//! to report; a stale or cancelled request never reaches here.

use crate::gui::locale::LocaleText;
use crate::user_failure::{self, OncePerCause, UserFailure};

/// The cause to show when the selected route and the alternate both failed;
/// on an actionability tie the selected route's own cause wins.
fn unrecovered_cause(
    selected: Option<&UserFailure>,
    alternate: Option<&UserFailure>,
) -> Option<UserFailure> {
    let causes = [selected?, alternate?];
    crate::overlay::process::chain::most_actionable(causes.into_iter()).cloned()
}

/// Tells the user why a current request stayed untranslated when both
/// routes failed: every time in the log, the first of each kind as a badge.
pub(super) fn report(
    notices: &OncePerCause,
    selected: Option<&UserFailure>,
    alternate: Option<&UserFailure>,
) {
    let Some(failure) = unrecovered_cause(selected, alternate) else {
        return;
    };
    crate::log_info!(
        "[RealtimeTranslate] no provider translated the request: kind={} detail={}",
        failure.kind.code(),
        failure.detail
    );
    if notices.first(failure.kind) {
        let title = LocaleText::get(&user_failure::ui_language())
            .live_translate
            .live_translate_title;
        user_failure::notify(&failure, Some(title));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_failure::FailureKind;

    fn cause(raw: &str, provider: &str) -> UserFailure {
        UserFailure::from_text(raw).at(provider, None)
    }

    #[test]
    fn the_most_actionable_cause_of_both_routes_is_shown() {
        let timeout = cause("request timed out", "groq");
        let outage = cause(
            "Google Translate request failed: http status: 503",
            "google-gtx",
        );
        let missing = cause("NO_API_KEY:groq", "groq");

        let shown = unrecovered_cause(Some(&timeout), Some(&missing)).unwrap();
        assert_eq!(shown.kind, FailureKind::MissingKey);

        let shown = unrecovered_cause(Some(&timeout), Some(&outage)).unwrap();
        assert_eq!(
            shown.provider.as_deref(),
            Some("groq"),
            "a tie keeps the selected route's cause"
        );
    }

    #[test]
    fn a_route_that_answered_leaves_nothing_to_show() {
        let timeout = cause("request timed out", "groq");
        assert_eq!(unrecovered_cause(Some(&timeout), None), None);
        assert_eq!(unrecovered_cause(None, Some(&timeout)), None);
        assert_eq!(unrecovered_cause(None, None), None);
    }
}
