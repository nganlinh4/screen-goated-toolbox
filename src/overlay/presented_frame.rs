//! The reveal signal shared by every WebView overlay.
//!
//! An overlay window must stay hidden until the browser has put its pixels on
//! screen; uncovering it earlier shows an undrawn (black) surface. Pages call
//! `window.__sgtAfterPresent(callback)` and tell their host from the callback.

/// Installs `window.__sgtAfterPresent`. Add it before any page script runs.
pub(crate) const SCRIPT: &str = include_str!("presented_frame.js");
