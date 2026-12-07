//! Session failure evidence: typed cancellation first, then the shared
//! classifier for everything a provider or the network reported.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::Result;

use crate::api::gemini_live::setup_failure::{live_api_key_error_code, live_failure_is_transient};

#[derive(Debug)]
pub(in crate::overlay::computer_control) struct SessionStopped;

impl std::fmt::Display for SessionStopped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("stopped")
    }
}

impl std::error::Error for SessionStopped {}

pub(in crate::overlay::computer_control) fn check_connection_attempt(
    stop: &AtomicBool,
    attempt_stop: Option<&AtomicBool>,
    deadline: Option<Instant>,
) -> Result<()> {
    if stop.load(Ordering::SeqCst)
        || attempt_stop.is_some_and(|attempt| attempt.load(Ordering::SeqCst))
    {
        return Err(SessionStopped.into());
    }
    anyhow::ensure!(
        deadline.is_none_or(|deadline| Instant::now() < deadline),
        "connection attempt deadline elapsed"
    );
    Ok(())
}

/// What a session failure means for the next step. The words shown to the
/// user come from [`crate::user_failure::UserFailure`] for the same error.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) enum SessionFailureKind {
    Stopped,
    /// A missing or rejected Gemini key: the shared credential notice applies.
    Credential,
    /// Retrying the same request soon can succeed (lost connection, outage,
    /// timeout, short rate limit).
    Transient,
    /// Something the user has to change first (quota, model, access, region).
    Final,
}

/// Cancellation keeps its typed identity; everything else goes through the
/// shared classifier, which reads typed provider reports (close frames, error
/// frames, HTTP upgrades) before any text.
pub(in crate::overlay::computer_control) fn failure_kind(
    error: &anyhow::Error,
) -> SessionFailureKind {
    if error.is::<SessionStopped>() {
        SessionFailureKind::Stopped
    } else if live_api_key_error_code(error).is_some() {
        SessionFailureKind::Credential
    } else if live_failure_is_transient(error) {
        SessionFailureKind::Transient
    } else {
        SessionFailureKind::Final
    }
}

#[cfg(test)]
mod tests;
