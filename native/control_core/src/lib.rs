//! Shared pure-Rust core for Screen Goated Toolbox Control across desktop and Android.
//!
//! Contains zero OS-specific or GUI dependencies. Platform hosts implement the
//! traits in [`host`] and invoke the portable state machines, grounding math,
//! Decision 2 client, model racing engine, step parser, and shared eyes/hands/stage
//! helpers exported here.

pub mod closeup;
pub mod diary;
pub mod ear;
pub mod eyes_shared;
pub mod hands_shared;
pub mod host;
pub mod jni_bridge;
pub mod judge;
pub mod key;
pub mod race;
pub mod retry;
pub mod session;
pub mod stage_shared;
pub mod steps;
pub mod trace;
pub mod types;

pub use host::{
    Cancel, Host, HostEyes, HostHands, HostLiveSocket, HostOrbAudio, HostRuntime, HostStage,
    HostTransport, HttpResponse, LiveFunctionCall, LiveGoAway, LivePoll, LiveServerFrame,
    LiveSessionResumption, LiveTextPart, LiveTransportError, StreamOutcome,
    live_failure_is_transient, live_report_is_transient, parse_server_frame,
};
pub use judge::{Answers, Batch as JudgeBatch, Choice, Evidence, Judge, encode_wav};
pub use key::{
    Button, Direction, KeyChord, KeyCode, is_system_chord, only_moves, parse_key_sequence,
};
pub use retry::{ChainFailure, CooldownCause, CooldownRegistry, FailureKind, ProviderError};
pub use steps::{Action, Batch, Pass, Passes, Plan, Step, Target};
pub use types::{
    Area, Control, ControlSummary, HostCapabilities, Job, LookRequest, ModelCatalog, ModelSpec,
    NativeCall, Outcome, PageText, Passage, Picture, PlaybackAction, PlaybackRequest,
    ProgramRequest, RejectedTarget, Report, ResolvedTargetInfo, Screen, Snapshot, StepResult,
    Stopped, SystemRequest, TabSummary, Trouble, View, WindowSummary, Work,
};
