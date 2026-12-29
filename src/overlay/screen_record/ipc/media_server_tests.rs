use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn http(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    String::from_utf8_lossy(&response).into_owned()
}

#[test]
fn media_urls_name_the_literal_loopback_address_the_server_binds() {
    let host: std::net::IpAddr = MEDIA_SERVER_HOST
        .parse()
        .expect("a host name such as localhost may resolve to an address the server never bound");
    assert!(host.is_loopback());
    let port = start_global_media_server().unwrap();
    let url = media_url(port, "a&b", r"C:\clips\take 1.mp4");
    assert_eq!(
        url,
        format!("http://{MEDIA_SERVER_HOST}:{port}/?path=C%3A%5Cclips%5Ctake%201.mp4&token=a%26b")
    );
    TcpStream::connect((host, port)).expect("server listens on the URL's address");
}

#[test]
fn reopen_reuses_the_server_and_playback_is_served_during_a_stalled_upload() {
    let port = start_global_media_server().unwrap();
    assert_eq!(
        start_global_media_server().unwrap(),
        port,
        "a second editor window must reuse the running server"
    );
    let token = MEDIA_SERVER_TOKEN.get().unwrap().clone();

    let mut random = [0u8; 8];
    getrandom::fill(&mut random).unwrap();
    let media = crate::paths::test_scratch_dir().join(format!(
        "sgt-media-server-{}-{}.mp4",
        std::process::id(),
        u64::from_ne_bytes(random)
    ));
    std::fs::write(&media, vec![7u8; 1000]).unwrap();
    super::super::managed_files::grant_picked_file(&media);

    let before_entries: std::collections::BTreeSet<_> = std::fs::read_dir(recordings_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();

    // An upload whose body never finishes arriving.
    let mut upload = TcpStream::connect(("127.0.0.1", port)).unwrap();
    upload
        .write_all(
            format!(
                "POST /write-temp HTTP/1.1\r\nHost: 127.0.0.1\r\nX-SGT-Token: {token}\r\nContent-Length: 1000000\r\n\r\npartial"
            )
            .as_bytes(),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));

    let started = std::time::Instant::now();
    let response = http(
        port,
        &format!(
            "GET /?path={}&token={token} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=0-9\r\nConnection: close\r\n\r\n",
            urlencoding::encode(&media.to_string_lossy())
        ),
    );
    assert!(response.starts_with("HTTP/1.1 206"), "{response}");
    assert!(started.elapsed() < Duration::from_secs(5));

    let past_end = http(
        port,
        &format!(
            "GET /?path={}&token={token} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=5000-\r\nConnection: close\r\n\r\n",
            urlencoding::encode(&media.to_string_lossy())
        ),
    );
    assert!(past_end.starts_with("HTTP/1.1 416"), "{past_end}");

    drop(upload);
    let cleanup_deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let current_entries: std::collections::BTreeSet<_> = std::fs::read_dir(recordings_dir())
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        let leaked: Vec<_> = current_entries
            .difference(&before_entries)
            .filter(|name| {
                let text = name.to_string_lossy();
                text.starts_with("restored_") || text.starts_with(".uploading-")
            })
            .cloned()
            .collect();
        if leaked.is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < cleanup_deadline,
            "truncated upload left managed files behind: {leaked:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::remove_file(media).unwrap();
}

#[test]
fn write_temp_publishes_complete_uploads_and_rejects_missing_or_oversize_length() {
    let port = start_global_media_server().unwrap();
    let token = MEDIA_SERVER_TOKEN.get().unwrap().clone();

    let complete = http(
        port,
        &format!(
            "POST /write-temp HTTP/1.1\r\nHost: 127.0.0.1\r\nX-SGT-Token: {token}\r\nContent-Length: 11\r\nConnection: close\r\n\r\nhello-video"
        ),
    );
    assert!(complete.starts_with("HTTP/1.1 200"), "{complete}");
    let body = complete.split("\r\n\r\n").nth(1).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(body).unwrap();
    let published = std::path::PathBuf::from(parsed["path"].as_str().unwrap());
    assert_eq!(std::fs::read(&published).unwrap(), b"hello-video");
    std::fs::remove_file(&published).unwrap();

    let missing_length = http(
        port,
        &format!(
            "POST /write-temp HTTP/1.1\r\nHost: 127.0.0.1\r\nX-SGT-Token: {token}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert!(
        missing_length.starts_with("HTTP/1.1 400"),
        "{missing_length}"
    );
}

#[test]
fn a_token_holder_cannot_read_files_the_recorder_does_not_own() {
    let port = start_global_media_server().unwrap();
    let token = MEDIA_SERVER_TOKEN.get().unwrap().clone();
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).unwrap();
    let secret = crate::paths::test_scratch_dir().join(format!(
        "sgt-media-secret-{}-{}.mp4",
        std::process::id(),
        u64::from_ne_bytes(random)
    ));
    std::fs::write(&secret, b"credentials").unwrap();
    let get = |path: &str| {
        http(
            port,
            &format!(
                "GET /?path={}&token={token} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                urlencoding::encode(path)
            ),
        )
    };

    let secret_path = secret.to_string_lossy().into_owned();
    for path in [
        secret_path.clone(),
        format!("{secret_path}::$DATA"),
        format!("{}\\..\\{}", recordings_dir().display(), "settings.json"),
        format!("{secret_path}.missing"),
    ] {
        let response = get(&path);
        assert!(response.starts_with("HTTP/1.1 403"), "{path}: {response}");
        assert!(!response.contains("credentials"), "{response}");
    }
    std::fs::remove_file(secret).unwrap();
}
