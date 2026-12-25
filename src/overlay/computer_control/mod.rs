//! Computer Control: an assistant that sees the screen, talks, uses the mouse
//! and keyboard, and draws on the screen. `docs/COMPUTER_CONTROL_DEVELOPMENT.md`
//! has the design and the measurements behind it.
//!
//! ```text
//!            ┌───────────── session (Decision 2 + Live) ──────────┐
//!  eyes ────►│ picture + names of controls                        │
//!  voice ───►│                              do / read ──► hands   │──► the PC
//!            │                              show ──────► stage    │──► the orb's window
//!            └────────────────────────────────────────────────────┘
//! ```

mod closeup;
mod diary;
mod eyes;
mod grounder;
mod hands;
mod judge;
mod leftovers;
mod lifecycle;
mod notice;
mod orb;
mod race;
mod session;
mod stage;
mod steps;
mod trace;

pub(crate) fn shutdown_grounder() {
    grounder::shutdown();
}

pub(crate) use leftovers::clear_retained_history;
pub use lifecycle::{is_active, show_overlay, stop_overlay};
