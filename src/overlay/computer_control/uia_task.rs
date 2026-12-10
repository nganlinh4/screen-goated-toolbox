//! UIA-grounded Computer Control primitives shared by the visible runtime.

use std::sync::{Arc, atomic::AtomicBool};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};

use crate::api::gemini_live::transport::set_socket_nonblocking;

use super::executor;
use super::grid::Grid;
use super::human_input::{self, HumanProfile};
use super::session::{self, Sock, View, connect_ws, send};
use super::uia::{self, UiElement};

mod anchors;
mod brain;
mod browser_dispatch;
mod consequential_checkpoint;
mod dispatch;
mod dispatch_guard;
mod dispatch_telemetry;
mod exact_edit_guard;
mod executable_provenance;
mod frame_identity;
mod harness_options;
mod keyboard_target_gate;
mod perception;
mod pointer_checkpoint;
mod postcondition;
mod prompt;
mod receipts;
mod render;
mod request_authorization;
mod resource_authorization;
mod resource_boundary;
mod setup_guard;
mod snapshot;
mod state_signature;
mod structural_authorization;
mod structural_edit;
mod tab_ownership;
#[cfg(test)]
mod turn_state_tests;
mod vision;
mod vision_verify;
use anchors::*;
pub(in crate::overlay::computer_control) use frame_identity::FrameSource;
use perception::*;
use postcondition::*;
#[cfg(test)]
pub(crate) use prompt::build_setup;
pub(crate) use prompt::{
    build_normal_setup, disable_live_search_for_key, live_search_enabled_for_key,
};
use render::*;
pub(super) use snapshot::{SnapshotFrame, snapshot};
use vision::*;
use vision_verify::*;

/// Reconnect the Live session using bounded prior-conversation context.
pub(super) fn reconnect(
    key: &str,
    reconnect_context: Option<&str>,
    search: bool,
    stop: &AtomicBool,
    attempt_stop: &AtomicBool,
    deadline: Instant,
) -> Result<Sock> {
    session::check_connection_attempt(stop, Some(attempt_stop), Some(deadline))?;
    let mut socket = connect_ws(key, stop, Some(attempt_stop), deadline)?;
    session::check_connection_attempt(stop, Some(attempt_stop), Some(deadline))?;
    socket
        .get_mut()
        .get_mut()
        .set_write_timeout(Some(Duration::from_secs(2)))?;
    let setup = prompt::build_normal_setup(reconnect_context, search)?;
    super::telemetry::record_model_setup(&setup, "reconnect");
    super::runtime::control::reconnect_attempt_effect(
        stop,
        Some(attempt_stop),
        Some(deadline),
        || send(&mut socket, setup),
    )?;
    session::wait_for_setup(&mut socket, || {
        session::check_connection_attempt(stop, Some(attempt_stop), Some(deadline))
    })?;
    session::check_connection_attempt(stop, Some(attempt_stop), Some(deadline))?;
    set_socket_nonblocking(&mut socket)?;
    Ok(socket)
}

/// The shared agent state and grounded tool dispatcher. One executor thread owns
/// it, while the runtime reader continues receiving audio and cancellation.
pub(super) struct Brain {
    pub dir: String,
    grid: Grid,
    profile: HumanProfile,
    dry: bool,
    pub target: Option<String>,
    pub view: View,
    zoomed: bool,
    whole_screen: bool,
    last_click: Option<(i32, i32)>,
    pub step: usize,
    active_action: Option<super::telemetry::ActionTrace>,
    current_turn_id: Option<u64>,
    source_frame: Option<FrameSource>,
    controlled_tab_id: Option<i64>,
    controlled_document_id: Option<String>,
    turn_tabs: tab_ownership::TurnTabOwnership,
    recent_actions: Vec<String>,
    advice_latches: Vec<String>,
    prev_state_sig: Option<String>,
    click_before: Option<Vec<u8>>,
    trail: Vec<String>,
    exact_edit_guard: exact_edit_guard::ExactEditGuard,
    structural_authorization: structural_authorization::StructuralAuthorization,
    resource_authorization: resource_authorization::ResourceAuthorization,
    consequential: consequential_checkpoint::ConsequentialLedger,
    wait_accum: f64,
    anchors: Vec<ClickAnchor>,
    next_anchor_id: u32,
    controller: super::controller::Controller,
    show_coarse_grid: bool,
    setup_guard: setup_guard::SetupGuard,
    keyboard_target_gate: keyboard_target_gate::KeyboardTargetGate,
}

pub(super) struct Grounded {
    pub frame_b64: String,
    pub source: FrameSource,
    pub state_text: String,
    pub postcondition: GroundPostcondition,
}

struct SemanticSurfaceState {
    elements: String,
    has_elements: bool,
    title: String,
    url: String,
    identity: super::controller::world::SurfaceIdentity,
}
