//! Windows audio devices for Computer Control sessions hosted by `sgt_control_core`.

pub(super) mod microphone;
pub(super) mod mouth;
#[cfg(test)]
mod rehearsal;

pub(in crate::overlay::computer_control) use super::host::lifecycle::{
    shown_control, shown_screen, stop_acting, submit_typed, tell, toggle_ear, toggle_voice,
};
pub(in crate::overlay::computer_control) use super::host::runtime::google_api_key as api_key;
