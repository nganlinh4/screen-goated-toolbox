use super::super::capture::CaptureWorker;
use super::*;
use crate::api::audio::capture_buffer::CaptureBuffer;

pub(super) mod capture_owner;
mod connect;
mod continuous;
mod drain;
mod lifecycle_adapter;
mod text_state;

use capture_owner::S2sCapture;
use continuous::run_live_translate_continuous;

pub fn run_gemini_live_s2s(
    audio_source: String,
    stop_signal: Arc<AtomicBool>,
    overlay_hwnd: HWND,
    translation_hwnd: Option<HWND>,
    state: SharedRealtimeState,
    session_id: u64,
    engine_revision: u64,
) -> Result<()> {
    let settings = load_settings()?;
    crate::log_info!(
        "[{}] start model={} target_language={} audio_source={}",
        settings.mode.log_tag(),
        settings.model,
        settings.target_language,
        audio_source
    );
    if !crate::overlay::realtime_webview::state::publish_if_engine_current(
        session_id,
        &stop_signal,
        engine_revision,
        || apply_tts_speed_for_s2s(&settings.speed),
    ) {
        return Ok(());
    }
    let pause = Arc::new(AtomicBool::new(false));
    let selected_pid = SELECTED_APP_PID.load(Ordering::SeqCst);
    let selected_pid = if audio_source == "device" {
        let selected_pid = if selected_pid == 0 {
            if !crate::overlay::realtime_webview::state::engine_is_current(engine_revision) {
                return Ok(());
            }
            crate::overlay::realtime_webview::app_selection::show_audio_app_selector_for_session(
                session_id,
                engine_revision,
                stop_signal.clone(),
                None,
            );
            wait_for_selected_app(stop_signal.clone(), session_id, engine_revision)?
        } else {
            Some(selected_pid)
        };
        // Device mode captures one app so the translated speech it plays is
        // never captured back; without a choice there is nothing to capture.
        match selected_pid {
            Some(pid)
                if crate::overlay::realtime_webview::state::engine_is_current(engine_revision) =>
            {
                Some(pid)
            }
            _ => return Ok(()),
        }
    } else {
        None
    };
    let mut capture = S2sCapture::open(
        selected_pid,
        stop_signal.clone(),
        pause,
        session_id,
        engine_revision,
        settings.mode,
    )?;
    if !crate::overlay::realtime_webview::state::publish_if_engine_current(
        session_id,
        &stop_signal,
        engine_revision,
        || {
            if let Ok(mut s) = state.lock() {
                s.set_transcription_method(
                    crate::api::realtime_audio::state::TranscriptionMethod::GeminiLiveS2s,
                );
            }
        },
    ) {
        return Ok(());
    }

    let (event_tx, event_rx) = mpsc::channel::<S2sEvent>();
    let backlog = super::backlog::begin_run(session_id, &stop_signal, engine_revision);
    let context_memory = Arc::new(Mutex::new(S2sContextMemory::default()));
    let run_stop = Arc::new(AtomicBool::new(false));
    let coordinator_stop = run_stop.clone();
    let coordinator_session_stopped = stop_signal.clone();
    let coordinator_state = state.clone();
    let coordinator_overlay = overlay_hwnd.0 as isize;
    let coordinator_translation = translation_hwnd.map(|hwnd| hwnd.0 as isize);
    let coordinator_context = context_memory.clone();
    let coordinator_backlog = backlog.clone();
    let mode = settings.mode;
    let coordinator = crate::bg_thread::spawn(move || {
        coordinate_output(
            event_rx,
            coordinator_stop,
            coordinator_session_stopped,
            session_id,
            engine_revision,
            HWND(coordinator_overlay as *mut std::ffi::c_void),
            coordinator_translation.map(|hwnd| HWND(hwnd as *mut std::ffi::c_void)),
            coordinator_state,
            coordinator_context,
            mode,
            coordinator_backlog,
        );
    });
    let mut run = S2sRunWorkers {
        stop: run_stop,
        coordinator: Some(coordinator),
        workers: Vec::new(),
    };

    if settings.mode == S2sMode::LiveTranslate {
        return run_live_translate_continuous(
            &mut capture,
            stop_signal,
            event_tx,
            overlay_hwnd,
            session_id,
            engine_revision,
            settings,
        );
    }

    let adaptive_vad = Arc::new(Mutex::new(AdaptiveS2sVadState::default()));
    let failures = Arc::new(S2sFailureGate::default());
    let mut segment_senders = Vec::with_capacity(SESSION_COUNT);
    for session_index in 0..SESSION_COUNT {
        let (segment_tx, segment_rx) = mpsc::channel::<Segment>();
        segment_senders.push(segment_tx);
        let resources = S2sSessionResources {
            event_tx: event_tx.clone(),
            stop_signal: run.stop.clone(),
            settings: settings.clone(),
            context_memory: context_memory.clone(),
            adaptive_vad: adaptive_vad.clone(),
        };
        let worker_failures = failures.clone();
        run.workers.push(crate::bg_thread::spawn(move || {
            session_worker(session_index, segment_rx, resources, worker_failures);
        }));
    }

    run_vad_loop(
        &mut capture,
        stop_signal,
        segment_senders,
        event_tx,
        overlay_hwnd,
        session_id,
        engine_revision,
        adaptive_vad,
        settings.mode,
        backlog,
        &failures,
    )
}

struct S2sRunWorkers {
    stop: Arc<AtomicBool>,
    coordinator: Option<std::thread::JoinHandle<()>>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

impl Drop for S2sRunWorkers {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(coordinator) = self.coordinator.take() {
            let _ = coordinator.join();
        }
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SourceUpdate {
    Pending,
    Keep,
    Replace(u32),
}

// Only refresh a process while startup is unresolved. The consumer can drain
// every packet before this poll, and the current input may start during lookup.
fn poll_capture_source(
    initial: u32,
    buffer: &CaptureBuffer,
    started: Instant,
    resolve: impl FnOnce() -> Option<u32>,
) -> SourceUpdate {
    let settled =
        || started.elapsed() >= Duration::from_secs(10) || buffer.signal_samples() >= FRAME_SAMPLES;
    if settled() {
        return SourceUpdate::Keep;
    }
    match resolve() {
        Some(pid) if pid != 0 && pid != initial => {
            if settled() {
                SourceUpdate::Keep
            } else {
                SourceUpdate::Replace(pid)
            }
        }
        _ => SourceUpdate::Pending,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "per-app capture refresh retains the run and capture identities"
)]
fn spawn_s2s_per_app_audio_pid_refresh(
    initial_pid: u32,
    capture: CaptureWorker,
    audio_buffer: CaptureBuffer,
    stop_signal: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    session_id: u64,
    engine_revision: u64,
    mode: S2sMode,
) -> Result<CaptureWorker> {
    CaptureWorker::spawn("sgt-per-app-pid-monitor", move |monitor_stop| {
        let mut capture = Some(capture);
        let started = Instant::now();
        let current = || {
            !monitor_stop.load(Ordering::Acquire)
                && !stop_signal.load(Ordering::Relaxed)
                && !is_stale_session(session_id)
                && crate::overlay::realtime_webview::state::engine_is_current(engine_revision)
                && !AUDIO_SOURCE_CHANGE.load(Ordering::SeqCst)
                && !TRANSCRIPTION_MODEL_CHANGE.load(Ordering::SeqCst)
        };
        let mut refresh_pending = true;
        while current() {
            if CaptureWorker::wait_for_stop(&monitor_stop, Duration::from_millis(100)) || !current()
            {
                break;
            }
            if !refresh_pending {
                continue;
            }
            let refreshed_pid = match poll_capture_source(
                initial_pid,
                &audio_buffer,
                started,
                crate::overlay::realtime_webview::app_selection::refresh_selected_audio_capture_pid,
            ) {
                SourceUpdate::Keep => {
                    refresh_pending = false;
                    continue;
                }
                SourceUpdate::Pending => continue,
                SourceUpdate::Replace(pid) => pid,
            };
            if !current() {
                break;
            }
            crate::log_info!(
                "[{}] restart per-app capture initial_pid={} refreshed_pid={} elapsed_ms={}",
                mode.log_tag(),
                initial_pid,
                refreshed_pid,
                started.elapsed().as_millis()
            );
            // The previous producer must finish before a replacement can publish samples.
            drop(capture.take());
            if !current() {
                break;
            }
            if !crate::overlay::realtime_webview::state::publish_if_engine_current(
                session_id,
                &stop_signal,
                engine_revision,
                || {
                    SELECTED_APP_PID.store(refreshed_pid, Ordering::SeqCst);
                },
            ) {
                break;
            }
            match start_per_app_capture(
                refreshed_pid,
                audio_buffer.clone(),
                stop_signal.clone(),
                pause.clone(),
                Some(
                    crate::api::realtime_audio::capture::RealtimeCaptureOwner::new(
                        session_id,
                        engine_revision,
                        stop_signal.clone(),
                    ),
                ),
            ) {
                Ok(replacement) => capture = Some(replacement),
                Err(error) => {
                    crate::log_info!(
                        "[{}] restart per-app capture failed refreshed_pid={} error={}",
                        mode.log_tag(),
                        refreshed_pid,
                        error
                    );
                    break;
                }
            }
            refresh_pending = false;
        }
        drop(capture);
    })
}

fn apply_tts_speed_for_s2s(speed: &str) {
    let mapped_speed = match speed {
        "Slow" => 85,
        "Fast" => 125,
        _ => 100,
    };
    crate::overlay::realtime_webview::state::REALTIME_TTS_SPEED
        .store(mapped_speed, Ordering::SeqCst);
    crate::overlay::realtime_webview::state::CURRENT_TTS_SPEED
        .store(mapped_speed, Ordering::SeqCst);
}

/// The app the user picked, `None` when the wait was cancelled or superseded,
/// or `NoAppSelected` when the selector timed out without a choice.
fn wait_for_selected_app(
    stop_signal: Arc<AtomicBool>,
    session_id: u64,
    engine_revision: u64,
) -> Result<Option<u32>> {
    let started = Instant::now();
    while !stop_signal.load(Ordering::SeqCst)
        && !is_stale_session(session_id)
        && crate::overlay::realtime_webview::state::engine_is_current(engine_revision)
        && !AUDIO_SOURCE_CHANGE.load(Ordering::SeqCst)
        && !TRANSCRIPTION_MODEL_CHANGE.load(Ordering::SeqCst)
    {
        let pid = SELECTED_APP_PID.load(Ordering::SeqCst);
        if pid > 0 {
            return Ok(Some(pid));
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(crate::api::realtime_audio::engine_failure::NoAppSelected.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(None)
}

#[cfg(test)]
mod source_tests {
    use super::*;

    #[test]
    fn active_input_does_not_need_a_backlog_to_settle() {
        let input = CaptureBuffer::default();
        let start = Instant::now();
        input.append_metered(&[0; FRAME_SAMPLES * 2], 0.0);
        assert_eq!(
            poll_capture_source(5, &input, start, || Some(5)),
            SourceUpdate::Pending
        );
        assert_eq!(
            poll_capture_source(5, &input, start, || Some(7)),
            SourceUpdate::Replace(7)
        );
        input.clear();
        for _ in 0..10 {
            input.append_metered(&[1; FRAME_SAMPLES / 10], 0.001);
            drop(input.take());
        }
        assert_eq!(input.len(), 0);
        assert_eq!(
            poll_capture_source(5, &input, start, || panic!("unexpected lookup")),
            SourceUpdate::Keep
        );
    }

    #[test]
    fn progress_during_lookup_rejects_a_stale_replacement() {
        let input = CaptureBuffer::default();
        let update = poll_capture_source(5, &input, Instant::now(), || {
            input.append_metered(&[1; FRAME_SAMPLES], 0.001);
            Some(7)
        });
        assert_eq!(update, SourceUpdate::Keep);
        let expired = Instant::now() - Duration::from_secs(11);
        assert_eq!(
            poll_capture_source(5, &CaptureBuffer::default(), expired, || panic!(
                "lookup past deadline"
            )),
            SourceUpdate::Keep
        );
    }
}
