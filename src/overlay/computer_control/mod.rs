//! Computer Control: a Windows host connected to the shared `sgt_control_core`
//! Dual-Core + Decision 2 engine.
//!
//! ```text
//!  sgt_control_core (session, Live, Action Core, Decision 2, race, steps, vet)
//!            ▲
//!            │ host/* adapters
//!            ├── eyes     (UIA, WIC capture, WinRT OCR, page text w/ viewport split)
//!            ├── hands    (SendInput, PowerShell 5.1, WASAPI, native, open, reins)
//!            ├── stage    (DirectComposition/WebView2 overlays, SVG sketches)
//!            ├── orb      (WebView2 assistant orb & IPC)
//!            └── grounder (optional local Deixis-0.8B)
//! ```

mod eyes;
mod grounder;
mod hands;
mod host;
mod leftovers;
mod notice;
mod orb;
mod session;
mod stage;

pub(crate) fn shutdown_grounder() {
    grounder::shutdown();
}

pub use host::lifecycle::{is_active, show_gui_only, show_overlay, show_text_only, stop_overlay};
pub(crate) use leftovers::clear_retained_history;
