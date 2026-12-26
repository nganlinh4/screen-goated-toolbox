//! Thin Windows host adapters implementing the `sgt_control_core::host` traits.

pub(super) mod capture;
pub(super) mod eyes;
pub(super) mod hands;
pub(super) mod lifecycle;
pub(super) mod orb_audio;
pub(super) mod runtime;
pub(super) mod stage;
pub(super) mod transport;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use sgt_control_core::host::{Host, HostTransport};
use sgt_control_core::judge::Judge;

use super::hands::LastShown;
use eyes::WindowsHostEyes;
use hands::WindowsHostHands;
use orb_audio::WindowsHostOrbAudio;
use runtime::WindowsHostRuntime;
use stage::WindowsHostStage;
use transport::WindowsHostTransport;

pub(super) struct WindowsSessionHost {
    pub host: Host,
    pub orb_audio: Arc<WindowsHostOrbAudio>,
}

pub(super) fn build_host(
    stop: Arc<AtomicBool>,
    voice_on: bool,
    ear_on: bool,
) -> WindowsSessionHost {
    let runtime = Arc::new(WindowsHostRuntime::new());
    let transport: Arc<dyn HostTransport> = Arc::new(WindowsHostTransport);
    let gemini_key = runtime.google_api_key_or_empty();
    let judge = Judge::new(gemini_key, Arc::clone(&transport))
        .with_model(runtime.catalog_snapshot().decision_model);
    let shown = LastShown::default();
    let eyes = Arc::new(WindowsHostEyes);
    let hands = Arc::new(WindowsHostHands::new(judge, shown));
    let stage = Arc::new(WindowsHostStage);
    let orb_audio = Arc::new(WindowsHostOrbAudio::new(stop, voice_on, ear_on));
    let host = Host {
        transport,
        eyes,
        hands,
        stage,
        orb_audio: Arc::clone(&orb_audio) as _,
        runtime: Arc::clone(&runtime) as _,
    };
    WindowsSessionHost { host, orb_audio }
}
