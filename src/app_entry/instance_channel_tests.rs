use super::super::instance_security::{ObjectSecurity, current_user_sid};
use super::*;
use std::sync::{Arc, Mutex};

fn unique(label: &str) -> String {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("sgt-{label}-test-{}-{nonce}", std::process::id())
}

#[test]
fn requests_round_trip_exact_paths_and_reject_malformed_input() {
    assert_eq!(decode_request(&encode_request(None).unwrap()), Some(None));
    let mut wide = r"C:\입력 & % ^ (x)\".encode_utf16().collect::<Vec<_>>();
    wide.push(0xd800);
    let path = PathBuf::from(std::ffi::OsString::from_wide(&wide));
    let encoded = encode_request(Some(&path)).unwrap();
    assert_eq!(decode_request(&encoded), Some(Some(path)));

    let mut odd = encoded.clone();
    odd.push(b'x');
    assert_eq!(decode_request(&odd), None);
    let mut embedded_nul = encoded;
    embedded_nul.extend([0, 0]);
    assert_eq!(decode_request(&embedded_nul), None);
    let mut restore_with_body = encode_request(None).unwrap();
    restore_with_body.push(b'x');
    assert_eq!(decode_request(&restore_with_body), None);
    let relative = encode_request(Some(Path::new("relative.txt"))).unwrap();
    assert_eq!(decode_request(&relative), None);
    assert_eq!(decode_request(b"SGT-ACTIVATION-0\x00"), None);
    assert_eq!(decode_request(&[]), None);
    assert!(encode_request(Some(Path::new("C:\\a\0b"))).is_err());
}

#[test]
fn the_owner_acknowledges_only_admitted_requests() {
    let sid = current_user_sid().unwrap();
    let security = ObjectSecurity::for_pipe(&sid).unwrap();
    let pipe = format!(r"\\.\pipe\{}", unique("activation"));
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&received);
    start_server(&pipe, &security, move |request| {
        sink.lock().unwrap().push(request);
        true
    })
    .unwrap();
    assert!(
        start_server(&pipe, &security, |_| true).is_err(),
        "a second server must not share the activation pipe"
    );

    let file = crate::paths::test_scratch_dir().join(unique("activation-file"));
    std::fs::write(&file, b"input").unwrap();
    let missing = file.with_extension("missing");
    let timeout = Duration::from_secs(10);
    deliver(&pipe, &sid, encode_request(None).unwrap(), timeout).unwrap();
    deliver(&pipe, &sid, encode_request(Some(&file)).unwrap(), timeout).unwrap();
    assert!(
        deliver(
            &pipe,
            &sid,
            encode_request(Some(&missing)).unwrap(),
            timeout
        )
        .is_err()
    );
    assert!(deliver(&pipe, &sid, b"not an activation".to_vec(), timeout).is_err());
    assert_eq!(*received.lock().unwrap(), vec![None, Some(file.clone())]);
    std::fs::remove_file(&file).unwrap();

    let refusing = format!(r"\\.\pipe\{}", unique("refusing"));
    start_server(&refusing, &security, |_| false).unwrap();
    assert!(deliver(&refusing, &sid, encode_request(None).unwrap(), timeout).is_err());

    // A pipe owned by any other account receives nothing and proves nothing.
    let squatted = format!(r"\\.\pipe\{}", unique("squatted"));
    let squatted_requests = Arc::new(Mutex::new(Vec::new()));
    let squatted_sink = Arc::clone(&squatted_requests);
    start_server(&squatted, &security, move |request| {
        squatted_sink.lock().unwrap().push(request);
        true
    })
    .unwrap();
    let other_account = "S-1-5-21-1-2-3-1002";
    assert_ne!(sid, other_account);
    let refused = deliver(
        &squatted,
        other_account,
        encode_request(None).unwrap(),
        timeout,
    );
    assert!(refused.unwrap_err().to_string().contains("another account"));
    assert!(squatted_requests.lock().unwrap().is_empty());

    let started = Instant::now();
    let absent = format!(r"\\.\pipe\{}", unique("absent"));
    let error = deliver(
        &absent,
        &sid,
        encode_request(None).unwrap(),
        Duration::from_millis(300),
    );
    assert!(error.is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn stalled_activation_client_does_not_block_later_handoffs() {
    let sid = current_user_sid().unwrap();
    let security = ObjectSecurity::for_pipe(&sid).unwrap();
    let pipe = format!(r"\\.\pipe\{}", unique("stalled-activation"));
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&received);
    start_server(&pipe, &security, move |request| {
        sink.lock().unwrap().push(request);
        true
    })
    .unwrap();

    // Connect and never write anything; the server must time out and disconnect
    // this client so a legitimate launch can still activate the owner.
    let stalled = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&pipe)
        .unwrap();
    deliver(
        &pipe,
        &sid,
        encode_request(None).unwrap(),
        Duration::from_secs(8),
    )
    .unwrap();
    drop(stalled);
    assert_eq!(*received.lock().unwrap(), vec![None]);
}
