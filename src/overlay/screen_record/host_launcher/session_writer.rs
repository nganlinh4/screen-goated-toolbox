//! One ordered authenticated request stream shared by command and ACK senders.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use sgt_recorder_protocol::{Command, MAX_JSON_BYTES, PROTOCOL_VERSION, Request};

use super::REQUEST_ID;

const WRITER_QUEUE_CAPACITY: usize = 32;

struct QueuedWrite {
    command: Command,
    reply: mpsc::SyncSender<Result<u64>>,
}

pub(super) struct SessionWriter {
    requests: Mutex<Option<mpsc::SyncSender<QueuedWrite>>>,
    closed: Arc<AtomicBool>,
}

impl SessionWriter {
    pub(super) fn new(token: String, mut output: impl Write + Send + 'static) -> Self {
        let closed = Arc::new(AtomicBool::new(false));
        let worker_closed = Arc::clone(&closed);
        let (sender, receiver) = mpsc::sync_channel::<QueuedWrite>(WRITER_QUEUE_CAPACITY);
        let _ = std::thread::Builder::new()
            .name("sgt-recorder-writer".to_string())
            .spawn(move || {
                while let Ok(item) = receiver.recv() {
                    let result = write_request(&token, &worker_closed, &mut output, item.command);
                    let _ = item.reply.send(result);
                }
            });
        Self {
            requests: Mutex::new(Some(sender)),
            closed,
        }
    }

    pub(super) fn send(&self, command: Command) -> Result<u64> {
        self.send_impl(command, None)
    }

    pub(super) fn send_before(&self, command: Command, deadline: Instant) -> Result<u64> {
        self.send_impl(command, Some(deadline))
    }

    fn send_impl(&self, command: Command, deadline: Option<Instant>) -> Result<u64> {
        anyhow::ensure!(
            !self.closed.load(Ordering::Acquire),
            "recorder session is closed"
        );
        command.validate().map_err(anyhow::Error::msg)?;
        let sender = self
            .requests
            .lock()
            .map_err(|_| anyhow!("recorder request writer is unavailable"))?
            .clone()
            .ok_or_else(|| anyhow!("recorder session is closed"))?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let mut item = QueuedWrite {
            command,
            reply: reply_tx,
        };
        if let Some(deadline) = deadline {
            loop {
                match sender.try_send(item) {
                    Ok(()) => break,
                    Err(mpsc::TrySendError::Disconnected(_)) => {
                        bail!("recorder session is closed");
                    }
                    Err(mpsc::TrySendError::Full(returned)) => {
                        item = returned;
                        if Instant::now() >= deadline {
                            bail!("recorder request write timed out");
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
            reply_rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|error| match error {
                    mpsc::RecvTimeoutError::Timeout => anyhow!("recorder request write timed out"),
                    mpsc::RecvTimeoutError::Disconnected => anyhow!("recorder session is closed"),
                })?
        } else {
            sender
                .send(item)
                .map_err(|_| anyhow!("recorder session is closed"))?;
            reply_rx
                .recv()
                .map_err(|_| anyhow!("recorder session is closed"))?
        }
    }

    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::Release);
        match self.requests.lock() {
            Ok(mut requests) => {
                requests.take();
            }
            Err(error) => {
                error.into_inner().take();
            }
        }
    }
}

fn write_request(
    token: &str,
    closed: &AtomicBool,
    output: &mut impl Write,
    command: Command,
) -> Result<u64> {
    anyhow::ensure!(
        !closed.load(Ordering::Acquire),
        "recorder session is closed"
    );
    let request_id = REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    let request = Request {
        protocol_version: PROTOCOL_VERSION,
        token: token.to_string(),
        request_id,
        command,
    };
    let mut body = serde_json::to_vec(&request)?;
    if body.len() > MAX_JSON_BYTES {
        bail!("recorder request exceeds protocol limit");
    }
    body.push(b'\n');
    output.write_all(&body)?;
    output.flush()?;
    Ok(request_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sgt_recorder_protocol::TOKEN_BYTES;
    use std::sync::Arc;

    struct SharedOutput(Arc<Mutex<Vec<u8>>>);
    impl Write for SharedOutput {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn close_does_not_wait_for_a_blocked_write_and_rejects_later_requests() {
        struct BlockedOutput(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
        impl Write for BlockedOutput {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.send(()).unwrap();
                self.1
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (entered, entry) = std::sync::mpsc::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let writer = Arc::new(SessionWriter::new(
            "01".repeat(TOKEN_BYTES),
            BlockedOutput(entered, blocked),
        ));
        let writing = writer.clone();
        let thread = std::thread::spawn(move || writing.send(Command::Ping));
        entry
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        let started = std::time::Instant::now();
        writer.close();
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert!(writer.send(Command::Ping).is_err());
        release.send(()).unwrap();
        thread.join().unwrap().unwrap();
        assert!(writer.send(Command::Ping).is_err());
        writer.close();
    }

    #[test]
    fn concurrent_commands_and_acks_keep_authenticated_request_order() {
        let token = "01".repeat(TOKEN_BYTES);
        let output = Arc::new(Mutex::new(Vec::new()));
        let writer = Arc::new(SessionWriter::new(
            token.clone(),
            SharedOutput(output.clone()),
        ));
        let threads: Vec<_> = (0..16)
            .map(|index| {
                let writer = writer.clone();
                std::thread::spawn(move || {
                    let command = if index % 2 == 0 {
                        Command::Ping
                    } else {
                        Command::SettingsAck {
                            event_id: index,
                            settings: None,
                            error: Some("denied".into()),
                        }
                    };
                    writer.send(command).unwrap();
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let bytes = output.lock().unwrap();
        let mut previous = 0;
        for line in bytes
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            let request: Request = serde_json::from_slice(line).unwrap();
            request.validate(&token, previous).unwrap();
            previous = request.request_id;
        }
        assert_ne!(previous, 0);
        drop(bytes);
        writer.close();
        assert!(writer.send(Command::Ping).is_err());
    }

    #[test]
    fn send_before_times_out_when_pipe_writer_is_blocked() {
        struct BlockedOutput(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
        impl Write for BlockedOutput {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let _ = self.0.send(());
                let _ = self.1.recv_timeout(std::time::Duration::from_secs(5));
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (entered, entry) = std::sync::mpsc::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let writer = Arc::new(SessionWriter::new(
            "01".repeat(TOKEN_BYTES),
            BlockedOutput(entered, blocked),
        ));
        let started = Instant::now();
        let error = writer
            .send_before(Command::Ping, started + Duration::from_millis(120))
            .unwrap_err();
        assert!(
            error.to_string().contains("timed out"),
            "unexpected error: {error:#}"
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        entry.recv_timeout(Duration::from_secs(2)).unwrap();
        let _ = release.send(());
        writer.close();
    }
}
