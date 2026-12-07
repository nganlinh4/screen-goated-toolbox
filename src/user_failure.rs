//! One answer to "what went wrong, in words the user can act on".
//!
//! API layers attach what the provider actually reported ([`ProviderError`])
//! or what failed locally ([`LocalFailure`]); every surface (preset results,
//! badges, live sessions, Computer Control) classifies the error once with
//! [`UserFailure::from_error`] and uses the same kind for its wording and for
//! whether retrying can help.
//!
//! ```text
//!  provider frame / HTTP body / close frame ─► ProviderError ─┐
//!  device / disk / download failure ───────► LocalFailure ───┼─► UserFailure { kind, provider, detail }
//!  legacy string errors ─────────────────────► text markers ──┘        │
//!                                         badge text ◄── text() ───────┤
//!                                         retry / give up ◄── is_transient()
//! ```

mod classify;
mod report;
#[cfg(test)]
mod tests;
mod wording;

use std::fmt;
use std::time::Duration;

pub(crate) use report::{
    FailureKind, ProviderError, cause_dropped_connection, dropped_connection_text, failure_kind,
    http_status, kind_of_text, provider_key, provider_of_text, typed_cause,
};

/// A failure on this computer (device, disk, download) with its cause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalFailure {
    pub kind: FailureKind,
    pub detail: String,
}

impl fmt::Display for LocalFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.code(), self.detail)
    }
}

impl std::error::Error for LocalFailure {}

pub(crate) fn local(kind: FailureKind, detail: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(LocalFailure {
        kind,
        detail: detail.into(),
    })
}

/// A classified failure, ready to be worded for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UserFailure {
    pub kind: FailureKind,
    /// Provider key, when known ("google", "groq", ...).
    pub provider: Option<String>,
    /// Display name of the model involved, when known.
    pub model: Option<String>,
    /// When the app itself paused the model (after rate limits or repeated
    /// failures), how long until it is tried again.
    pub retry_after: Option<Duration>,
    /// The underlying cause on one line, for logs and the `Other` hint.
    pub detail: String,
    /// An `Offline` connection that was open and then dropped, rather than
    /// one that could not be made; worded as a lost connection.
    pub connection_lost: bool,
}

/// The longest cause text a badge shows; full chains belong in the log.
const DETAIL_LIMIT: usize = 180;

impl UserFailure {
    pub(crate) fn from_error(error: &anyhow::Error) -> Self {
        classify::from_error(error)
    }

    pub(crate) fn from_text(text: &str) -> Self {
        classify::from_text(text)
    }

    /// The same failure, attributed to the provider and model the caller
    /// actually used, which is surer than anything read from error text.
    pub(crate) fn at(mut self, provider: &str, model: Option<&str>) -> Self {
        if !provider.trim().is_empty() {
            self.provider = Some(provider_key(provider));
        }
        if let Some(model) = model.filter(|model| !model.trim().is_empty()) {
            self.model = Some(model.to_string());
        }
        self
    }

    /// Badge title and hint in the UI language. `feature` names what failed
    /// ("Text-to-speech", "Computer Control") for causes without a kind.
    pub(crate) fn text(&self, lang: &str, feature: Option<&str>) -> (String, String) {
        wording::text(self, lang, feature)
    }

    /// One sentence for places that show a single line (result windows,
    /// status lines): the headline, then what to do.
    pub(crate) fn sentence(&self, lang: &str, feature: Option<&str>) -> String {
        let (title, hint) = self.text(lang, feature);
        join_sentence(&title, &hint)
    }

    /// The headline alone, without closing punctuation, to name the cause
    /// inside another sentence ("Gemini quota reached — trying Llama").
    pub(crate) fn headline(&self, lang: &str) -> String {
        let (title, _) = self.text(lang, None);
        title.trim_end_matches(['.', '!', '?']).to_string()
    }

    /// Like [`Self::text`], for surfaces whose unclassified causes are
    /// internal (pipelines, workers): the hint says what to do instead of
    /// quoting the cause, which stays in the log.
    pub(crate) fn plain_text(&self, lang: &str, feature: Option<&str>) -> (String, String) {
        wording::plain_text(self, lang, feature)
    }

    /// The badge for a part that failed to download or install: its name in
    /// the title, the cause (connection, disk, damaged file) as the hint.
    pub(crate) fn component_text(&self, name: &str, lang: &str) -> (String, String) {
        wording::component_text(self, name, lang)
    }

    /// The cause without a provider name, for downloads, installs and file
    /// writes: the connection, the disk, a file in use, a damaged download.
    pub(crate) fn local_hint(&self, lang: &str) -> String {
        wording::local_hint(self, lang)
    }

    /// [`Self::local_hint`] only when the kind names a cause on this
    /// computer or its connection; `None` for provider and unknown causes.
    pub(crate) fn local_cause(&self, lang: &str) -> Option<String> {
        wording::local_cause(self, lang)
    }

    /// [`Self::plain_text`] as one line, for a status label.
    pub(crate) fn plain_sentence(&self, lang: &str, feature: Option<&str>) -> String {
        let (title, hint) = self.plain_text(lang, feature);
        join_sentence(&title, &hint)
    }
}

impl FailureKind {
    /// How much a cause tells the user, to pick one cause among several
    /// attempts: something only they can fix, then a passing condition,
    /// then an unclassified error.
    pub(crate) fn actionability(self) -> u8 {
        match self {
            Self::Other => 1,
            kind if kind.is_transient() => 2,
            _ => 3,
        }
    }
}

/// A long-running session (Live Translate, subtitles) repeats the same
/// failure on every request; the user is told once per cause.
#[derive(Default)]
pub(crate) struct OncePerCause(std::sync::Mutex<std::collections::HashSet<FailureKind>>);

impl OncePerCause {
    /// Whether this is the session's first failure of `kind`.
    pub(crate) fn first(&self, kind: FailureKind) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(kind)
    }
}

/// A headline and its hint as one line: "Title. Hint".
pub(crate) fn join_sentence(title: &str, hint: &str) -> String {
    if hint.is_empty() {
        title.to_string()
    } else if title.is_empty() {
        hint.to_string()
    } else if title.ends_with(['.', '!', '?']) {
        format!("{title} {hint}")
    } else {
        format!("{title}. {hint}")
    }
}

/// The current UI language, without blocking on a busy settings lock: while
/// another thread holds it (exit, a long save), the last language read.
pub(crate) fn ui_language() -> String {
    match crate::APP.try_lock() {
        Ok(app) => {
            let language = app.config.ui_language.clone();
            drop(app);
            remember_ui_language(&language);
            language
        }
        Err(_) => LAST_UI_LANGUAGE
            .read()
            .map(|language| language.clone())
            .unwrap_or_default(),
    }
}

static LAST_UI_LANGUAGE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Notes the UI language for [`ui_language`] to use while settings are busy.
pub(crate) fn remember_ui_language(language: &str) {
    if let Ok(mut last) = LAST_UI_LANGUAGE.write()
        && *last != language
    {
        language.clone_into(&mut last);
    }
}

/// Show one red badge for a failure. Identical badges already on screen are
/// refreshed rather than stacked by the status compositor.
pub(crate) fn notify(failure: &UserFailure, feature: Option<&str>) {
    let (title, hint) = failure.text(&ui_language(), feature);
    notify_worded(failure, feature, &title, &hint);
}

/// Show one red badge for a failure whose surface words it itself (a part
/// name in the title, or what still works in the hint).
pub(crate) fn notify_worded(failure: &UserFailure, feature: Option<&str>, title: &str, hint: &str) {
    crate::log_info!(
        "[UserFailure] kind={} provider={} feature={} detail={}",
        failure.kind.code(),
        failure.provider.as_deref().unwrap_or("-"),
        feature.unwrap_or("-"),
        failure.detail
    );
    crate::overlay::auto_copy_badge::show_detailed_notification(
        title,
        hint,
        crate::overlay::auto_copy_badge::NotificationType::Error,
    );
}

/// Show one red badge for a failure on this computer (a save, a file, a
/// download): `title` says what failed, the hint names the cause in words
/// without a provider.
pub(crate) fn notify_local(title: &str, error: &anyhow::Error) {
    let failure = UserFailure::from_error(error);
    notify_worded(&failure, None, title, &failure.local_hint(&ui_language()));
}

/// Classify and show an error in one step.
pub(crate) fn notify_error(error: &anyhow::Error, feature: Option<&str>) -> UserFailure {
    let failure = UserFailure::from_error(error);
    notify(&failure, feature);
    failure
}

/// The cause on one line, without internal markers, cut to badge length.
pub(crate) fn one_line(text: &str) -> String {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= DETAIL_LIMIT {
        return line;
    }
    let cut: String = line.chars().take(DETAIL_LIMIT - 1).collect();
    format!("{}…", cut.trim_end())
}
