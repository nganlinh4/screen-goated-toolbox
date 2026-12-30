use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

#[test]
fn routine_refresh_keeps_the_previous_value_until_the_new_one_arrives() {
    let cache = StatusCache::new();
    let (tx, rx) = mpsc::channel();
    cache.get(
        Duration::ZERO,
        || 11,
        move || {
            let _ = tx.send(());
        },
    );
    rx.recv_timeout(Duration::from_secs(3)).unwrap();

    let (go, wait) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    let delay = Duration::from_secs(10);
    let during = cache.get(
        delay,
        move || {
            wait.recv_timeout(Duration::from_secs(3)).unwrap();
            12
        },
        move || {
            let _ = tx.send(());
        },
    );
    let concurrent = cache.get(delay, || 13, || {});
    go.send(()).unwrap();
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!((during, concurrent), (Some(11), Some(11)));
    assert_eq!(cache.get(delay, || 14, || {}), Some(12));
}

#[test]
fn failed_refresh_clears_the_last_good_result_and_backs_off() {
    let cache = StatusCache::new();
    let (tx, rx) = mpsc::channel();
    cache.get(
        Duration::ZERO,
        || 11,
        move || {
            let _ = tx.send(());
        },
    );
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let (tx, rx) = mpsc::channel();
    let during = cache.get(
        Duration::ZERO,
        || panic!("probe failure"),
        move || {
            let _ = tx.send(());
        },
    );
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let state = cache.state.lock().unwrap();
    assert_eq!(during, Some(11));
    assert!(state.value.is_none());
    assert!(!state.running);
    assert!(state.expires > Instant::now());
}

#[test]
fn blocked_probe_does_not_block_caller_or_spawn_replacement() {
    let cache = StatusCache::new();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (wake_tx, wake_rx) = mpsc::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let first_calls = calls.clone();
    assert!(
        cache
            .get(
                Duration::from_secs(10),
                move || {
                    first_calls.fetch_add(1, Ordering::SeqCst);
                    entered_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    1
                },
                move || {
                    let _ = wake_tx.send(());
                }
            )
            .is_none()
    );
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    cache.invalidate();
    let next_calls = calls.clone();
    assert!(
        cache
            .get(
                Duration::from_secs(10),
                move || {
                    next_calls.fetch_add(1, Ordering::SeqCst);
                    2
                },
                || {}
            )
            .is_none()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    release_tx.send(()).unwrap();
    wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let (tx, rx) = mpsc::channel();
    assert!(
        cache
            .get(
                Duration::from_secs(10),
                || 2,
                move || {
                    let _ = tx.send(());
                }
            )
            .is_none()
    );
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(cache.get(Duration::from_secs(10), || 3, || {}), Some(2));
}

#[test]
fn panicking_probe_releases_reservation_without_fabricating_status() {
    let cache = StatusCache::<u32>::new();
    let (tx, rx) = mpsc::channel();
    assert!(
        cache
            .get(
                Duration::from_secs(10),
                || panic!("injected failure"),
                move || {
                    let _ = tx.send(());
                }
            )
            .is_none()
    );
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    {
        let mut state = cache.state.lock().unwrap();
        assert!(!state.running);
        assert!(state.value.is_none());
        state.expires = Instant::now();
    }
    let (tx, rx) = mpsc::channel();
    assert!(
        cache
            .get(
                Duration::from_secs(10),
                || 7,
                move || {
                    let _ = tx.send(());
                }
            )
            .is_none()
    );
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(cache.get(Duration::from_secs(10), || 8, || {}), Some(7));
}

#[test]
fn invalidation_discards_a_completed_snapshot() {
    let cache = StatusCache::new();
    let (tx, rx) = mpsc::channel();
    cache.get(
        Duration::from_secs(10),
        || 9,
        move || {
            let _ = tx.send(());
        },
    );
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(cache.get(Duration::from_secs(10), || 0, || {}), Some(9));
    cache.invalidate();
    assert!(cache.get(Duration::from_secs(10), || 10, || {}).is_none());
}

#[test]
fn wake_panic_during_probe_unwind_is_contained() {
    const CHILD_ENV: &str = "SGT_STATUS_CACHE_UNWIND_CHILD";
    if std::env::var_os(CHILD_ENV).is_some() {
        let cache = StatusCache::<u8>::new();
        cache.state.lock().unwrap().running = true;
        let woke = Arc::new(AtomicUsize::new(0));
        let wake_count = woke.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = ProbeGuard {
                cache: cache.clone(),
                generation: 0,
                result: None,
                wake: Box::new(move || {
                    wake_count.fetch_add(1, Ordering::SeqCst);
                    panic!("injected wake failure");
                }),
            };
            panic!("injected probe failure");
        }));
        assert!(result.is_err());
        assert_eq!(woke.load(Ordering::SeqCst), 1);
        assert!(!cache.state.lock().unwrap().running);
        return;
    }

    let module = module_path!().split_once("::").unwrap().1;
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg(format!(
            "{module}::wake_panic_during_probe_unwind_is_contained"
        ))
        .env(CHILD_ENV, "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "isolated panic probe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
fn failed_scan_is_unavailable_until_retry_or_explicit_invalidation() {
    let cache = StatusCache::new();
    let (tx, rx) = mpsc::channel();
    let ttl = Duration::from_secs(10);
    cache.get(
        ttl,
        || Err(()),
        move || {
            let _ = tx.send(());
        },
    );
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(cache.get(ttl, || Ok(1), || {}), Some(Err(())));
    assert!(!cache.state.lock().unwrap().running);
    cache.invalidate();
    assert_eq!(cache.get(ttl, || Ok(2), || {}), None);
}

#[test]
fn identical_status_renews_expiry_without_an_immediate_repaint() {
    let cache = StatusCache::new();
    let (tx, rx) = mpsc::channel();
    cache.get(
        Duration::ZERO,
        || 11,
        move || {
            let _ = tx.send(());
        },
    );
    rx.recv_timeout(Duration::from_secs(3)).unwrap();

    let (tx, rx) = mpsc::channel();
    let ttl = Duration::from_secs(30);
    assert_eq!(
        cache.get(
            ttl,
            || 11,
            move || {
                let _ = tx.send(());
            }
        ),
        Some(11)
    );
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(3)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    let (value, delay) = cache.poll(ttl, || 12, || || {});
    assert_eq!(value, Some(11));
    assert!(delay > Duration::ZERO && delay <= ttl);
    assert!(!cache.state.lock().unwrap().running);
}
