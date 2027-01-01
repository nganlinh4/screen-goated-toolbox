//! Keeps connections to model providers ready, because opening a secure one can
//! take as long as a short answer.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::first_token::{self, FirstTokenGuard};
use super::{RequestTimeouts, UREQ_RESPONSE_AGENT, with_request_timeout};
use crate::api::providers::Provider;
use crate::task_runtime::{TaskClass, spawn_detached};

const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// Triggers this close together share one prepared connection.
const PREPARE_INTERVAL: Duration = Duration::from_secs(20);
const STREAM_END_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_STREAM_END_BYTES: u64 = 16 * 1024;

static PREPARED: LazyLock<Mutex<HashMap<&'static str, Instant>>> = LazyLock::new(Default::default);

fn origin(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "google" => "https://generativelanguage.googleapis.com/",
        "groq" => "https://api.groq.com/",
        "openrouter" => "https://openrouter.ai/api/v1",
        "nvidia" => "https://integrate.api.nvidia.com/",
        _ => return None,
    })
}

/// Gets `model_id` ready in the background, for a request that follows once the
/// user has selected, typed or spoken its input: opens a connection to its
/// provider, or starts the reader on this PC.
pub(crate) fn prepare_for_model(model_id: &str) {
    if is_on_this_pc(model_id) {
        crate::overlay::screen_translate::prepare_reader();
        return;
    }
    let Some(origin) = usable_origin(model_id) else {
        return;
    };
    if !claim(&PREPARED, origin, Instant::now()) {
        return;
    }
    spawn_detached(TaskClass::Io, "provider-connection", move || {
        if let Err(error) = open(origin) {
            crate::log_info!("[Provider] {origin} was not prepared: {error}");
        }
    });
}

fn is_on_this_pc(model_id: &str) -> bool {
    crate::model_config::get_model_by_id(model_id)
        .is_some_and(|model| Provider::from_wire(&model.provider) == Some(Provider::Local))
}

/// The provider's address when its first request can go out: switched on, with a key.
fn usable_origin(model_id: &str) -> Option<&'static str> {
    let app = crate::APP.lock().ok()?;
    let model =
        crate::model_config::get_model_by_id_with_custom(model_id, &app.config.custom_models)?;
    crate::retry_model_chain::provider_is_available(&model.provider, &app.config)
        .then(|| origin(&model.provider))
        .flatten()
}

fn claim(
    prepared: &Mutex<HashMap<&'static str, Instant>>,
    origin: &'static str,
    now: Instant,
) -> bool {
    let mut prepared = prepared.lock().unwrap_or_else(PoisonError::into_inner);
    let due = prepared
        .get(origin)
        .is_none_or(|last| now.duration_since(*last) >= PREPARE_INTERVAL);
    if due {
        prepared.insert(origin, now);
    }
    due
}

/// A request without a key or a body; its connection stays in the shared pool.
fn open(origin: &str) -> Result<(), ureq::Error> {
    with_request_timeout(UREQ_RESPONSE_AGENT.head(origin), Some(OPEN_TIMEOUT))
        .config()
        .max_redirects(0)
        .build()
        .call()
        .map(drop)
}

/// Reads what follows a stream's last event, so its connection can be used again.
pub(crate) fn finish_stream(reader: impl Read + Send + 'static) {
    spawn_detached(TaskClass::Io, "provider-stream-end", move || {
        let limits = RequestTimeouts::uniform(STREAM_END_TIMEOUT);
        let _deadline = FirstTokenGuard::new(true, Some(limits), &None);
        first_token::begin_attempt();
        let _ = std::io::copy(&mut reader.take(MAX_STREAM_END_BYTES), &mut std::io::sink());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::client::with_stream_limits;
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;

    const STREAM: &[u8] =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\ne\r\ndata: [DONE]\n\n\r\n";

    /// A keep-alive server that reports which connection served each request.
    fn keep_alive_server() -> (String, mpsc::Receiver<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}/", listener.local_addr().unwrap());
        let (served, requests) = mpsc::channel();
        std::thread::spawn(move || {
            for (connection, socket) in listener.incoming().enumerate() {
                let served = served.clone();
                std::thread::spawn(move || serve(socket.unwrap(), connection, &served));
            }
        });
        (origin, requests)
    }

    fn serve(mut socket: TcpStream, connection: usize, served: &mpsc::Sender<usize>) {
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        loop {
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                if reader.read_line(&mut head).unwrap_or(0) == 0 {
                    return;
                }
            }
            let _ = served.send(connection);
            if head.starts_with("GET /stream") {
                socket.write_all(STREAM).unwrap();
                std::thread::sleep(Duration::from_millis(40));
                socket.write_all(b"0\r\n\r\n").unwrap();
            } else {
                socket
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_prepared_connection_serves_the_next_request() {
        let (origin, requests) = keep_alive_server();
        open(&origin).unwrap();
        with_stream_limits(UREQ_RESPONSE_AGENT.get(&origin))
            .call()
            .unwrap();
        assert_eq!(requests.iter().take(2).collect::<Vec<_>>(), [0, 0]);
    }

    #[test]
    fn a_finished_stream_leaves_its_connection_for_the_next_request() {
        let (origin, requests) = keep_alive_server();
        let response = with_stream_limits(UREQ_RESPONSE_AGENT.get(format!("{origin}stream")))
            .call()
            .unwrap();
        let mut reader = BufReader::new(response.into_body().into_reader());
        let mut last_event = String::new();
        reader.read_line(&mut last_event).unwrap();
        assert_eq!(last_event, "data: [DONE]\n");
        finish_stream(reader);
        std::thread::sleep(Duration::from_millis(400));
        UREQ_RESPONSE_AGENT.get(&origin).call().unwrap();
        assert_eq!(requests.iter().take(2).collect::<Vec<_>>(), [0, 0]);
    }

    #[test]
    fn repeated_triggers_prepare_once() {
        let prepared = Mutex::default();
        let start = Instant::now();
        assert!(claim(&prepared, "groq", start));
        assert!(!claim(&prepared, "groq", start + Duration::from_secs(1)));
        assert!(claim(&prepared, "google", start + Duration::from_secs(1)));
        assert!(claim(&prepared, "groq", start + PREPARE_INTERVAL));
    }

    #[test]
    fn only_shared_agent_providers_are_prepared() {
        for provider in ["google", "groq", "openrouter", "nvidia"] {
            assert!(origin(provider).is_some_and(|origin| origin.starts_with("https://")));
        }
        for provider in ["ollama", "gemini-live", "google-gtx", "qrserver", "local"] {
            assert_eq!(origin(provider), None);
        }
    }
}
