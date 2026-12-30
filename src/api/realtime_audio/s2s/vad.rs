use super::*;

/// Noise floor a fresh gate assumes before it has heard any frame.
const INITIAL_NOISE_FLOOR: f32 = 0.004;

/// Adaptive speech gate: a frame is speech when its RMS clears a threshold
/// that follows the learned noise floor.
struct SpeechGate {
    noise_floor: f32,
}

impl SpeechGate {
    fn new() -> Self {
        Self {
            noise_floor: INITIAL_NOISE_FLOOR,
        }
    }

    /// Classifies one frame, then learns the noise floor from it.
    fn classify(&mut self, rms: f32) -> bool {
        let speech_threshold = speech_threshold_for_noise(self.noise_floor);
        let is_speech = rms >= speech_threshold || rms >= ABSOLUTE_SPEECH_RMS;
        self.noise_floor = update_noise_floor(self.noise_floor, rms, speech_threshold, is_speech);
        is_speech
    }
}

/// A segment cut from the frame stream, before the send gate.
pub(super) struct VadCut {
    pub(super) samples: Vec<i16>,
    /// Index of the segment's first sample in the stream pushed so far.
    pub(super) start_sample: usize,
    pub(super) speech_frames: usize,
    pub(super) peak_rms: f32,
}

/// What one frame did to the segmenter.
pub(super) enum VadStep {
    /// The frame joined the preroll or the open segment.
    Buffered,
    /// The frame opened a segment.
    SpeechStarted,
    /// The frame closed a segment.
    Cut(VadCut),
}

/// Frame-by-frame speech segmentation, shared by live capture and batch input
/// so the two cannot drift. A segment opens on a speech frame with the audio
/// just before it, and closes after `END_SILENCE_FRAMES` of silence once it
/// holds `TARGET_SEGMENT_SAMPLES`, or at `MAX_SEGMENT_SAMPLES`.
///
/// Canonical for Android's `S2sVadSegmenter`; both replay
/// `parity-fixtures/gemini-s2s-vad/segmentation.json`.
pub(super) struct VadSegmenter {
    gate: SpeechGate,
    /// The most recent samples while no segment is open, current frame included.
    preroll: VecDeque<i16>,
    active: Vec<i16>,
    active_start_sample: usize,
    active_speech_frames: usize,
    active_peak_rms: f32,
    silence_frames: usize,
    pushed_samples: usize,
}

impl VadSegmenter {
    pub(super) fn new() -> Self {
        Self {
            gate: SpeechGate::new(),
            preroll: VecDeque::new(),
            active: Vec::new(),
            active_start_sample: 0,
            active_speech_frames: 0,
            active_peak_rms: 0.0,
            silence_frames: 0,
            pushed_samples: 0,
        }
    }

    pub(super) fn push_frame(&mut self, frame: &[i16]) -> VadStep {
        let rms = calculate_rms(frame);
        let is_speech = self.gate.classify(rms);
        self.pushed_samples += frame.len();

        if self.active.is_empty() {
            // The preroll already ends with this frame, so a speech frame
            // enters its segment exactly once, as the preroll's tail.
            self.preroll.extend(frame);
            let excess = self.preroll.len().saturating_sub(PREROLL_SAMPLES);
            self.preroll.drain(..excess);
            if !is_speech {
                return VadStep::Buffered;
            }
            self.active_start_sample = self.pushed_samples - self.preroll.len();
            self.active.extend(self.preroll.drain(..));
            self.active_speech_frames = 1;
            self.active_peak_rms = rms;
            self.silence_frames = 0;
            return VadStep::SpeechStarted;
        }

        self.active.extend(frame);
        self.active_peak_rms = self.active_peak_rms.max(rms);
        if is_speech {
            self.active_speech_frames += 1;
            self.silence_frames = 0;
        } else {
            self.silence_frames += 1;
        }

        let long_enough = self.active.len() >= MIN_SEGMENT_SAMPLES;
        let target_hit = self.active.len() >= TARGET_SEGMENT_SAMPLES;
        let max_hit = self.active.len() >= MAX_SEGMENT_SAMPLES;
        let silence_hit = target_hit && self.silence_frames >= END_SILENCE_FRAMES;
        if long_enough && (silence_hit || max_hit) {
            VadStep::Cut(self.take_cut())
        } else {
            VadStep::Buffered
        }
    }

    /// Ends the stream: `tail` is the final partial frame. The open segment
    /// is returned when it is long enough to send.
    pub(super) fn finish(mut self, tail: &[i16]) -> Option<VadCut> {
        if !tail.is_empty() {
            if self.active.is_empty() {
                self.active_start_sample = self.pushed_samples;
            }
            self.active.extend(tail);
        }
        (self.active.len() >= MIN_SEGMENT_SAMPLES).then(|| self.take_cut())
    }

    /// Forgets audio heard before a playback epoch change; an open segment
    /// keeps collecting.
    #[cfg(not(feature = "recorder-worker"))]
    fn clear_preroll(&mut self) {
        self.preroll.clear();
    }

    /// Drops all buffered audio after a capture restart. The learned noise
    /// floor describes the room, so it stays.
    #[cfg(not(feature = "recorder-worker"))]
    fn discard_audio(&mut self) {
        self.preroll.clear();
        self.active.clear();
        self.active_speech_frames = 0;
        self.active_peak_rms = 0.0;
        self.silence_frames = 0;
    }

    fn take_cut(&mut self) -> VadCut {
        self.silence_frames = 0;
        VadCut {
            samples: std::mem::take(&mut self.active),
            start_sample: self.active_start_sample,
            speech_frames: std::mem::take(&mut self.active_speech_frames),
            peak_rms: std::mem::take(&mut self.active_peak_rms),
        }
    }
}

/// Hands cut segments that pass the adaptive send gate to the session workers.
#[cfg(not(feature = "recorder-worker"))]
struct SegmentQueue {
    segment_senders: Vec<mpsc::Sender<Segment>>,
    event_tx: mpsc::Sender<S2sEvent>,
    adaptive_vad: Arc<Mutex<AdaptiveS2sVadState>>,
    backlog: Arc<super::backlog::S2sBacklogRun>,
    mode: S2sMode,
    next_segment_id: u64,
}

#[cfg(not(feature = "recorder-worker"))]
impl SegmentQueue {
    /// Queues `cut` unless the send gate skips it. Returns `false` when the
    /// segment's worker is gone.
    fn submit(&mut self, cut: VadCut, playback_epoch: Option<u64>) -> bool {
        let queued_at = Instant::now();
        let segment = Segment::new(
            self.next_segment_id,
            cut.samples,
            cut.speech_frames,
            cut.peak_rms,
        );
        let vad_snapshot = adaptive_vad_snapshot(&self.adaptive_vad);
        if !is_segment_worth_sending(&segment, vad_snapshot) {
            log_adaptive_vad_skip(&segment, vad_snapshot);
            return true;
        }
        let worker = (segment.id as usize) % self.segment_senders.len();
        let audio_ms = samples_to_ms(segment.samples.len());
        let _ = self.event_tx.send(S2sEvent::Queued {
            id: segment.id,
            audio_ms,
            queued_at,
            playback_epoch,
            backlog: self.backlog.lease(audio_ms),
        });
        eprintln!(
            "[{}][Segment] queued id={} worker={} audio_ms={} samples={} speech_frames={} speech_ratio={:.2} speech_like_ratio={:.2} confidence={:.2} strictness={:.2} mean_rms={:.4} peak_rms={:.4} peak_sample={:.4} backlog_ms={}",
            self.mode.log_tag(),
            segment.id,
            worker,
            audio_ms,
            segment.samples.len(),
            segment.speech_frames,
            segment_speech_ratio(&segment),
            segment_speech_like_ratio(&segment),
            segment_speech_confidence(&segment),
            vad_snapshot.strictness,
            segment.mean_rms,
            segment.peak_rms,
            segment_peak_sample(&segment),
            s2s_backlog_ms()
        );
        if self.segment_senders[worker].send(segment).is_err() {
            return false;
        }
        self.next_segment_id += 1;
        true
    }
}

/// Consume complete frames with one move of the incomplete tail. A cancelled
/// epoch discards the remainder, including the tail, before capture resumes.
#[cfg(not(feature = "recorder-worker"))]
fn consume_frames(pending: &mut Vec<i16>, mut visit: impl FnMut(&[i16]) -> bool) {
    let (frames, tail) = pending.as_chunks::<FRAME_SAMPLES>();
    for frame in frames {
        if !visit(frame) {
            pending.clear();
            return;
        }
    }
    let consumed = pending.len() - tail.len();
    if consumed != 0 {
        pending.drain(..consumed);
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "VAD loop needs the audio buffer, stop signal, senders, overlay, and session/mode context"
)]
#[cfg(not(feature = "recorder-worker"))]
pub(super) fn run_vad_loop(
    capture: &mut super::live::capture_owner::S2sCapture,
    stop_signal: Arc<AtomicBool>,
    segment_senders: Vec<mpsc::Sender<Segment>>,
    event_tx: mpsc::Sender<S2sEvent>,
    overlay_hwnd: HWND,
    session_id: u64,
    engine_revision: u64,
    adaptive_vad: Arc<Mutex<AdaptiveS2sVadState>>,
    mode: S2sMode,
    backlog: Arc<super::backlog::S2sBacklogRun>,
    failures: &S2sFailureGate,
) -> Result<()> {
    let mut pending = Vec::<i16>::new();
    let mut segmenter = VadSegmenter::new();
    let mut active_playback_epoch = None;
    let mut queue = SegmentQueue {
        segment_senders,
        event_tx,
        adaptive_vad,
        backlog,
        mode,
        next_segment_id: 0,
    };
    let mut input_epoch = capture.epoch();

    while !stop_signal.load(Ordering::Relaxed)
        && crate::overlay::realtime_webview::state::engine_is_current(engine_revision)
    {
        if let Some(error) = failures.take_fatal() {
            return Err(error);
        }
        let stale_session = is_stale_session(session_id);
        let audio_changed = AUDIO_SOURCE_CHANGE.load(Ordering::SeqCst);
        let model_changed = TRANSCRIPTION_MODEL_CHANGE.load(Ordering::SeqCst);
        let language_changed = LANGUAGE_CHANGE.load(Ordering::SeqCst);
        if stale_session || audio_changed || model_changed || language_changed {
            break;
        }

        if capture.needs_reopen() {
            pending.clear();
            segmenter.discard_audio();
            capture.reopen()?;
            input_epoch = capture.epoch();
            continue;
        }

        let current_epoch = crate::api::tts::TTS_MANAGER.realtime_epoch();
        if current_epoch != input_epoch {
            pending.clear();
            segmenter.clear_preroll();
            capture.buffer().clear();
            input_epoch = current_epoch;
        }

        if !overlay_hwnd.is_invalid() {
            unsafe {
                if !windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(overlay_hwnd)).as_bool()
                {
                    stop_signal.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }

        capture.buffer().drain_into(&mut pending);
        consume_frames(&mut pending, |frame| {
            if crate::api::tts::TTS_MANAGER.realtime_epoch() != input_epoch {
                segmenter.clear_preroll();
                return false;
            }
            let rms = calculate_rms(frame);
            crate::overlay::realtime_webview::state::publish_if_engine_current(
                session_id,
                &stop_signal,
                engine_revision,
                || {
                    REALTIME_RMS.store(rms.to_bits(), Ordering::Relaxed);
                    if !overlay_hwnd.is_invalid() {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                Some(overlay_hwnd),
                                WM_VOLUME_UPDATE,
                                windows::Win32::Foundation::WPARAM(0),
                                windows::Win32::Foundation::LPARAM(0),
                            );
                        }
                    }
                },
            );

            match segmenter.push_frame(frame) {
                VadStep::Buffered => {}
                VadStep::SpeechStarted => active_playback_epoch = capture.playback_epoch(),
                VadStep::Cut(cut) => {
                    if !queue.submit(cut, active_playback_epoch) {
                        stop_signal.store(true, Ordering::SeqCst);
                        return false;
                    }
                }
            }
            true
        });

        std::thread::sleep(Duration::from_millis(20));
    }

    if !stop_signal.load(Ordering::SeqCst)
        && !is_stale_session(session_id)
        && crate::overlay::realtime_webview::state::engine_is_current(engine_revision)
        && !AUDIO_SOURCE_CHANGE.load(Ordering::SeqCst)
        && !TRANSCRIPTION_MODEL_CHANGE.load(Ordering::SeqCst)
        && !LANGUAGE_CHANGE.load(Ordering::SeqCst)
        && let Some(cut) = segmenter.finish(&[])
    {
        queue.submit(cut, active_playback_epoch);
    }
    Ok(())
}

pub(super) fn collect_vad_segments(samples: Vec<i16>) -> Vec<TimedSegment> {
    let mut segmenter = VadSegmenter::new();
    let mut segment_id = 0u64;
    let mut output = Vec::new();
    let (frames, tail) = samples.as_chunks::<FRAME_SAMPLES>();
    for frame in frames {
        if let VadStep::Cut(cut) = segmenter.push_frame(frame) {
            push_timed_segment(&mut output, &mut segment_id, cut);
        }
    }
    if let Some(cut) = segmenter.finish(tail) {
        push_timed_segment(&mut output, &mut segment_id, cut);
    }
    output
}

pub(super) fn group_timed_segments(
    timed_segments: Vec<TimedSegment>,
    source_samples: &[i16],
    group_budget: usize,
) -> Vec<TimedSegment> {
    if timed_segments.len() <= 1 {
        return timed_segments;
    }
    let max_group_sec = (group_budget.clamp(5, 120) as f64 * 0.25).clamp(2.5, 12.0);
    let max_gap_sec = 1.2;
    let max_group_items = 10usize;
    let mut output = Vec::new();
    let mut group_start_index = 0usize;
    while group_start_index < timed_segments.len() {
        let first = &timed_segments[group_start_index];
        let mut group_end_index = group_start_index;
        let mut group_items = 1usize;
        while group_end_index + 1 < timed_segments.len() {
            let current = &timed_segments[group_end_index];
            let next = &timed_segments[group_end_index + 1];
            let next_total_sec =
                (next.end_sample.saturating_sub(first.start_sample)) as f64 / 16_000.0;
            let gap_sec = (next.start_sample.saturating_sub(current.end_sample)) as f64 / 16_000.0;
            if group_items >= max_group_items
                || gap_sec > max_gap_sec
                || next_total_sec > max_group_sec
            {
                break;
            }
            group_end_index += 1;
            group_items += 1;
        }
        let last = &timed_segments[group_end_index];
        let start_sample = first.start_sample.min(source_samples.len());
        let end_sample = last.end_sample.min(source_samples.len()).max(start_sample);
        let samples = source_samples[start_sample..end_sample].to_vec();
        let speech_frames = timed_segments[group_start_index..=group_end_index]
            .iter()
            .map(|timed| timed.segment.speech_frames)
            .sum();
        let peak_rms = timed_segments[group_start_index..=group_end_index]
            .iter()
            .map(|timed| timed.segment.peak_rms)
            .fold(0.0f32, f32::max);
        output.push(TimedSegment {
            segment: Segment::new(first.segment.id, samples, speech_frames, peak_rms),
            start_sample,
            end_sample,
        });
        group_start_index = group_end_index + 1;
    }
    crate::log_info!(
        "[GeminiS2S][VADGroup] input_segments={} grouped_segments={} budget={} max_group_sec={:.2}",
        timed_segments.len(),
        output.len(),
        group_budget,
        max_group_sec
    );
    output
}

fn push_timed_segment(output: &mut Vec<TimedSegment>, segment_id: &mut u64, cut: VadCut) {
    let segment = Segment::new(*segment_id, cut.samples, cut.speech_frames, cut.peak_rms);
    *segment_id += 1;
    if !is_segment_worth_sending(&segment, AdaptiveS2sVadSnapshot::default()) {
        return;
    }
    let end_sample = cut.start_sample + segment.samples.len();
    output.push(TimedSegment {
        segment,
        start_sample: cut.start_sample,
        end_sample,
    });
}

#[cfg(all(test, not(feature = "recorder-worker")))]
#[path = "vad_tests.rs"]
mod tests;
