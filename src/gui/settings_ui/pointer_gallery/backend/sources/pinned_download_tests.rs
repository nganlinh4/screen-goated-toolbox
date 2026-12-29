use super::*;
use sha2::{Digest as _, Sha256};
use std::io::{Read as _, Write as _};
use std::net::TcpListener;

const BODY: &[u8] = b"pinned cursor bytes";

fn body_pin() -> PinnedBytes {
    let digest = Sha256::digest(BODY)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    PinnedBytes {
        size: BODY.len() as u64,
        sha256: Box::leak(digest.into_boxed_str()),
    }
}

/// Serves `body` once over plain HTTP on loopback and returns its URL.
fn serve_once(body: &'static [u8]) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/cursor.cur", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut byte = [0_u8; 1];
        while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
            request.push(byte[0]);
        }
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(header.as_bytes()).unwrap();
        stream.write_all(body).unwrap();
    });
    (url, server)
}

#[test]
fn stream_accepts_only_the_exact_pinned_bytes() {
    let pin = body_pin();
    let check = |bytes: &[u8]| matches_pin(bytes, &mut std::io::sink(), pin);
    assert_eq!(check(BODY), Ok(true));

    let mut altered = BODY.to_vec();
    altered[0] ^= 1;
    assert_eq!(check(&altered), Ok(false), "same size, different digest");

    let longer = [BODY, b"x"].concat();
    assert!(check(&longer).is_err(), "growth past the pin stops early");
    assert_eq!(
        check(&BODY[..BODY.len() - 1]),
        Ok(false),
        "truncated source"
    );

    let oversized = PinnedBytes {
        size: MAX_CURSOR_SOURCE_BYTES + 1,
        ..pin
    };
    assert!(matches_pin(BODY, &mut std::io::sink(), oversized).is_err());
}

#[test]
fn download_publishes_matching_bytes() {
    let dir = crate::paths::TestTempDir::new("cursor-pin");
    let destination = dir.join("pointer.cur");
    let (url, server) = serve_once(BODY);
    download_pinned(&url, &destination, body_pin()).unwrap();
    server.join().unwrap();
    assert_eq!(fs::read(&destination).unwrap(), BODY);
    assert!(!destination.with_extension("tmp").exists());
}

#[test]
fn download_never_publishes_tampered_bytes() {
    let dir = crate::paths::TestTempDir::new("cursor-pin");
    let destination = dir.join("pointer.cur");
    let (url, server) = serve_once(b"pinned cursor bytez");
    let error = download_pinned(&url, &destination, body_pin()).unwrap_err();
    server.join().unwrap();
    assert!(error.contains("SHA-256"), "{error}");
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn download_rejects_a_declared_size_that_differs_from_the_pin() {
    let dir = crate::paths::TestTempDir::new("cursor-pin");
    let destination = dir.join("pointer.cur");
    let (url, server) = serve_once(b"a much longer replacement payload");
    let error = download_pinned(&url, &destination, body_pin()).unwrap_err();
    server.join().unwrap();
    assert!(error.contains("pinned size"), "{error}");
    assert!(!destination.exists());
}

#[test]
fn cached_archive_is_reused_only_while_it_matches_its_pin() {
    let dir = crate::paths::TestTempDir::new("cursor-pin");
    let archive = dir.join("_source.zip");
    fs::write(&archive, BODY).unwrap();
    // A matching cache never touches the network.
    ensure_pinned_archive("http://127.0.0.1:9/unreachable", &archive, body_pin()).unwrap();
    assert!(open_pinned_archive(&archive, body_pin()).unwrap().is_some());

    fs::write(&archive, b"stale unverified archive").unwrap();
    let (url, server) = serve_once(BODY);
    let result = ensure_pinned_archive(&url, &archive, body_pin()).unwrap();
    server.join().unwrap();
    assert_eq!(fs::read(&archive).unwrap(), b"stale unverified archive");
    let verified = dir.join("_source.verified.zip");
    assert_eq!(result.0, verified);
    assert!(fs::write(&verified, b"edited during extraction").is_err());
    drop(result);
    assert_eq!(fs::read(&verified).unwrap(), BODY);
    let offline = "http://127.0.0.1:9/unreachable";
    assert_eq!(
        ensure_pinned_archive(offline, &archive, body_pin())
            .unwrap()
            .0,
        verified
    );
    fs::write(&verified, b"edited backup").unwrap();
    assert!(ensure_pinned_archive(offline, &archive, body_pin()).is_err());
    assert_eq!(fs::read(&verified).unwrap(), b"edited backup");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn download_never_replaces_a_destination_or_an_unrelated_temp_file() {
    let dir = crate::paths::TestTempDir::new("cursor-pin");
    let path = dir.join("pointer.cur");
    let temp = path.with_extension("tmp");
    fs::write(&temp, b"notes").unwrap();
    fs::write(&path, b"edited").unwrap();
    let (url, server) = serve_once(BODY);
    let result = download_pinned(&url, &path, body_pin());
    server.join().unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read(path).unwrap(), b"edited");
    assert_eq!(fs::read(temp).unwrap(), b"notes");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}
