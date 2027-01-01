use super::super::failure::Stage;
use crate::component_registry::ai_worker::launch::{Launch, Waiting};
use crate::component_registry::local_asr::Runtime;
use crate::component_registry::screen_text_detector;
use crate::process_job::{Input, OwnedProcess};
use anyhow::{Context, Result, bail};
use sgt_screen_text_detector_protocol::{
    recognition::CaptureReadings,
    stream::{self, Event, Hello, Request},
};
use std::io::{BufReader, BufWriter, Read as _};
use std::os::windows::ffi::OsStrExt as _;
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
};
use std::time::{Duration, Instant};

static CLIENT: LazyLock<super::client_slot::ClientSlot<Client>> =
    LazyLock::new(super::client_slot::ClientSlot::new);

pub(crate) fn prepare(cancelled: Arc<AtomicBool>) {
    let Some(mut client) = CLIENT.begin_prepare(Arc::clone(&cancelled)) else {
        return;
    };
    crate::bg_thread::spawn(move || {
        crate::log_info!("[Screen Translate] incremental preparation queued");
        match Client::start(&cancelled) {
            Ok(value) => {
                client.value = Some(value);
                if !cancelled.load(Ordering::Acquire) {
                    client.retain();
                }
            }
            Err(error) if !cancelled.load(Ordering::Acquire) => {
                crate::log_info!("[Screen Translate] incremental preparation failed: {error:#}")
            }
            Err(_) => {}
        }
    });
}

pub(crate) fn stop() {
    CLIENT.stop();
}

pub(crate) fn shutdown_for_exit() {
    CLIENT.shutdown(Duration::from_secs(2));
}

pub(crate) fn detect(
    jpeg: &[u8],
    width: u32,
    height: u32,
    cancelled: &Arc<AtomicBool>,
    mut event: impl FnMut(Event) -> Result<()>,
) -> Result<()> {
    super::super::image_payload::validate_detector_input(jpeg, width, height)?;
    let mut slot = CLIENT.acquire(Arc::clone(cancelled))?;
    loop {
        if slot.value.is_none() {
            slot.value = Some(Client::start(cancelled)?);
        }
        let client = slot.value.as_mut().expect("initialized client");
        let mut delivered = false;
        let mut refused = false;
        let result = client.capture(jpeg, width, height, cancelled, &mut |value| {
            delivered = true;
            event(value).inspect_err(|_| refused = true)
        });
        let resources = Arc::clone(&client.resources);
        if client.reusable {
            slot.retain();
        }
        let Err(error) = result else {
            return Ok(());
        };
        let reader_failed = !refused && !cancelled.load(Ordering::Acquire);
        // What was already shown cannot be read again, but the next screen can.
        if !(reader_failed && give_up_on_graphics(&resources, &error)) || delivered {
            return Err(error.context(Stage::Reading));
        }
        slot.value = None;
    }
}

/// Downloads what the reader needs and is not here yet.
fn ready(cancelled: &Arc<AtomicBool>) -> Result<Launch> {
    let names = &crate::gui::locale::LocaleText::get(&crate::user_failure::ui_language())
        .auxiliary
        .managed_tools;
    let waiting = Waiting {
        name: names.tool_screen_translate_detector,
        failed: Stage::ComponentDownload,
        progress: &|_, _| {},
    };
    Launch::ensure(
        &screen_text_detector::WORKER,
        Runtime::for_this_pc(),
        cancelled,
        &waiting,
    )
}

/// Whether the processor should read from now on, because the graphics card failed.
fn give_up_on_graphics(resources: &Launch, error: &anyhow::Error) -> bool {
    let gives_up = resources.runtime() == Runtime::Graphics && Runtime::give_up_on_graphics();
    if gives_up {
        crate::log_info!(
            "[Screen Translate] the processor reads from now on, the graphics card failed: {error:#}"
        );
    }
    gives_up
}

struct QueuedPipeRequest {
    id: u64,
    request: Request,
    reply: mpsc::SyncSender<Result<(), String>>,
}

struct PipeWriter {
    requests: mpsc::SyncSender<QueuedPipeRequest>,
}

impl PipeWriter {
    fn new(stdin: Input) -> Self {
        let (tx, rx) = mpsc::sync_channel::<QueuedPipeRequest>(4);
        let _ = crate::bg_thread::spawn_named("sgt-detector-stdin".to_string(), move || {
            let mut writer = BufWriter::new(stdin);
            while let Ok(item) = rx.recv() {
                let result = stream::write_request(&mut writer, item.id, &item.request)
                    .map_err(|e| format!("{e:#}"));
                let _ = item.reply.send(result);
            }
        });
        Self { requests: tx }
    }

    fn write_before(&self, id: u64, request: Request, deadline: Instant) -> Result<()> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let mut item = QueuedPipeRequest {
            id,
            request,
            reply: reply_tx,
        };
        loop {
            match self.requests.try_send(item) {
                Ok(()) => break,
                Err(mpsc::TrySendError::Disconnected(_)) => bail!("detector stdin closed"),
                Err(mpsc::TrySendError::Full(returned)) => {
                    item = returned;
                    if Instant::now() >= deadline {
                        bail!("detector stdin write timed out");
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        reply_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| anyhow::anyhow!("detector stdin write timed out"))?
            .map_err(anyhow::Error::msg)
    }
}

struct Client {
    child: OwnedProcess,
    stdin: PipeWriter,
    responses: Receiver<Result<(u64, Event), String>>,
    resources: Arc<Launch>,
    next_id: u64,
    /// The last capture ended cleanly, so this worker can take another one. A
    /// reported error leaves it false: after a graphics reset every later capture
    /// on the same worker would fail as well.
    reusable: bool,
}

impl Client {
    /// Downloads report their own part; everything after is the reader starting.
    fn start(cancelled: &Arc<AtomicBool>) -> Result<Self> {
        loop {
            let resources = Arc::new(ready(cancelled)?);
            match Self::launch(Arc::clone(&resources), cancelled) {
                Err(error)
                    if !cancelled.load(Ordering::Acquire)
                        && give_up_on_graphics(&resources, &error) => {}
                client => return client.context(Stage::ReaderStart),
            }
        }
    }

    fn launch(resources: Arc<Launch>, cancelled: &Arc<AtomicBool>) -> Result<Self> {
        let language = crate::APP
            .lock()
            .map(|app| app.config.ui_language.clone())
            .unwrap_or_else(|_| "en".to_string());
        let locale = crate::gui::locale::LocaleText::get(&language).screen_translate;
        let warmup_progress = super::warmup::WarmupProgress::start(
            locale.screen_translate_title,
            locale.screen_translate_preparing,
        );
        let wide = |path: &std::path::Path| path.as_os_str().encode_wide().collect();
        let mut nonce = [0_u8; 32];
        getrandom::fill(&mut nonce).map_err(|e| anyhow::anyhow!("worker nonce: {e}"))?;
        let models = resources.model_dir();
        let hello = Hello {
            nonce,
            runtime_dir: wide(resources.runtime_dir()),
            detector_model: wide(&models.join("detector.onnx")),
            reader_catalog: wide(&models.join("readers.json")),
        };
        let mut child = resources.spawn(["--stdio"], cancelled)?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.take_stdin(), child.take_stdout(), child.take_stderr())
        else {
            bail!("worker pipes missing");
        };
        child.resume()?;
        let (sender, responses) = mpsc::sync_channel(8);
        crate::bg_thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match stream::read_event(&mut reader) {
                    Ok(value) => {
                        if sender.send(Ok(value)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = sender.send(Err(error.to_string()));
                        break;
                    }
                }
            }
        });
        crate::bg_thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut bytes = [0_u8; 2048];
            let mut pending = String::new();
            while let Ok(count) = reader.read(&mut bytes) {
                if count == 0 {
                    break;
                }
                pending.push_str(&String::from_utf8_lossy(&bytes[..count]));
                while let Some(end) = pending.find('\n') {
                    let line = pending.drain(..=end).collect::<String>();
                    if line.starts_with("[DetectorPerf]") {
                        crate::log_info!("[Screen Translate] {}", line.trim_end());
                    }
                }
                if pending.len() > 8192 {
                    pending.clear();
                }
            }
        });
        let mut client = Self {
            child,
            stdin: PipeWriter::new(stdin),
            responses,
            resources,
            next_id: 2,
            reusable: false,
        };
        let hello_deadline = Instant::now() + Duration::from_secs(180);
        if let Err(error) = client
            .stdin
            .write_before(1, Request::Hello(hello), hello_deadline)
        {
            let _ = client.child.terminate();
            return Err(error);
        }
        match client.receive(1, hello_deadline, cancelled)? {
            Event::Ready {
                nonce: echoed,
                version,
            } if echoed == nonce && version == client.resources.version() => {
                warmup_progress.finish();
                Ok(client)
            }
            Event::Error { message } => bail!("incremental worker initialization: {message}"),
            _ => bail!("incremental worker handshake identity mismatch"),
        }
    }

    fn capture(
        &mut self,
        jpeg: &[u8],
        width: u32,
        height: u32,
        cancelled: &AtomicBool,
        on_event: &mut impl FnMut(Event) -> Result<()>,
    ) -> Result<()> {
        self.reusable = false;
        if cancelled.load(Ordering::Acquire) {
            self.reusable = true;
            bail!("incremental OCR cancelled before submission");
        }
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .context("capture identity exhausted")?;
        // Idle deadline advances only after a validated event. Total work is bounded separately.
        let mut total_deadline = Instant::now() + Duration::from_secs(120);
        let write_deadline = (Instant::now() + Duration::from_secs(20)).min(total_deadline);
        if let Err(error) =
            self.stdin
                .write_before(id, Request::Capture(jpeg.to_vec()), write_deadline)
        {
            let _ = self.child.terminate();
            return Err(error);
        }
        let mut state = None;
        let mut count = 0;
        loop {
            let event = self.receive(
                id,
                (Instant::now() + Duration::from_secs(20)).min(total_deadline),
                cancelled,
            )?;
            match &event {
                Event::Geometry {
                    width: w,
                    height: h,
                    regions,
                    ..
                } if state.is_none() && *w == width && *h == height => {
                    count = regions.len();
                    total_deadline = Instant::now() + Duration::from_secs(120);
                    state = Some(CaptureReadings::new(id, regions.iter().map(|r| r.id))?);
                }
                Event::Reading { completion } => state
                    .as_mut()
                    .context("reading preceded geometry")?
                    .accept(completion.clone())?,
                Event::Finished { count: finished } if *finished == count => {
                    state
                        .take()
                        .context("capture completed without geometry")?
                        .finish()?;
                    self.reusable = true;
                    on_event(event)?;
                    return Ok(());
                }
                Event::Error { message } => bail!("incremental OCR: {message}"),
                Event::Cancelled => bail!("unexpected incremental OCR cancellation"),
                _ => bail!("invalid incremental OCR event sequence"),
            }
            on_event(event)?;
        }
    }

    fn receive(&mut self, id: u64, deadline: Instant, cancelled: &AtomicBool) -> Result<Event> {
        loop {
            if cancelled.load(Ordering::Acquire) {
                let cancel_deadline = Instant::now() + Duration::from_millis(500);
                if self
                    .stdin
                    .write_before(id, Request::Cancel, cancel_deadline)
                    .is_ok()
                {
                    self.reusable = drain_cancel(&self.responses, id, Duration::from_secs(2));
                } else {
                    let _ = self.child.terminate();
                }
                bail!("incremental OCR cancelled");
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("incremental OCR timed out");
            }
            match self
                .responses
                .recv_timeout(remaining.min(Duration::from_millis(20)))
            {
                Ok(Ok((response_id, event))) if response_id == id => return Ok(event),
                Ok(Ok(_)) => bail!("incremental OCR response identity mismatch"),
                Ok(Err(error)) => bail!("incremental OCR protocol: {error}"),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    bail!("incremental OCR worker disconnected")
                }
            }
        }
    }
}

fn drain_cancel(
    responses: &Receiver<Result<(u64, Event), String>>,
    id: u64,
    timeout: Duration,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        match responses.recv_timeout(remaining) {
            Ok(Ok((response_id, Event::Cancelled | Event::Finished { .. })))
                if response_id == id =>
            {
                return true;
            }
            Ok(Ok((response_id, Event::Reading { .. } | Event::Geometry { .. })))
                if response_id == id => {}
            _ => return false,
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.stop_within(Duration::from_millis(500));
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod live_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_keeps_a_worker_only_after_its_own_clean_ending() {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok((7, Event::Cancelled))).unwrap();
        assert!(drain_cancel(&rx, 7, Duration::from_millis(10)));
        tx.send(Ok((
            7,
            Event::Error {
                message: "graphics device was removed".into(),
            },
        )))
        .unwrap();
        assert!(!drain_cancel(&rx, 7, Duration::from_millis(10)));
        tx.send(Ok((8, Event::Finished { count: 0 }))).unwrap();
        assert!(!drain_cancel(&rx, 7, Duration::from_millis(10)));
        assert!(!drain_cancel(&rx, 7, Duration::from_millis(1)));
    }
}
