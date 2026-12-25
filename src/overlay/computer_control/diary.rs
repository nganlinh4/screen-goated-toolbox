//! The timeline of a session, printed while rehearsing.
//!
//! The app itself keeps no such record: what people say, and what is on their
//! screen, must not end up in a log.

#[cfg(test)]
pub(super) fn note(what: &str, details: impl FnOnce() -> String) {
    use std::sync::LazyLock;
    use std::time::Instant;
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    println!(
        "@{:>7} {what:<8} {}",
        START.elapsed().as_millis(),
        details()
    );
}

#[cfg(not(test))]
pub(super) fn note(_: &str, _: impl FnOnce() -> String) {}
