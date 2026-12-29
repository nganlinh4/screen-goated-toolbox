use super::*;
use crate::crash_report::storage::{self, Identity};
use std::sync::atomic::{AtomicU32, Ordering};

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = crate::paths::test_scratch_dir().join(format!(
            "sgt-crash-retention-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_session(root: &Path, created: u64, role: &str) -> PathBuf {
    let mut identity = Identity::current().unwrap();
    identity.pid = u32::MAX;
    identity.created = created;
    identity.role = role.to_owned();
    let dir = root.join(identity.session());
    std::fs::create_dir(&dir).unwrap();
    storage::write_report(
        &dir.join("identity.json"),
        &serde_json::to_string(&identity).unwrap(),
    )
    .unwrap();
    dir
}

#[test]
fn console_control_exits_do_not_evict_earlier_crash_incident() {
    let root = TestDir::new("console-control");
    let crash = make_session(&root.0, 1, "host");
    std::fs::write(crash.join("panic-0.txt"), "fatal panic").unwrap();
    std::fs::write(
        crash.join("exit.txt"),
        "exit_code=0x00000001\nexit_intent_recorded=false\n",
    )
    .unwrap();

    for number in 2..=14 {
        let session = make_session(&root.0, number, "host");
        let code = if number % 2 == 0 {
            "0x00000082"
        } else {
            "0xC000013A"
        };
        std::fs::write(
            session.join("exit-intent.txt"),
            "requested_exit_code=0x00000082\nreason=console-control\n",
        )
        .unwrap();
        std::fs::write(
            session.join("exit.txt"),
            format!("exit_code={code}\nexit_intent_recorded=true\n"),
        )
        .unwrap();
    }

    prune(&root.0).unwrap();
    assert!(
        crash.join("panic-0.txt").exists(),
        "intentional console-control stops must not evict an earlier crash incident"
    );
    assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 9);
}

#[test]
fn the_last_observer_stays_inside_the_completed_session_limits() {
    let root = TestDir::new("final-session");
    let incident = make_session(&root.0, 1, "host");
    std::fs::write(incident.join("panic-0.txt"), "panic").unwrap();
    let report = "exit_code=0x00000000\nexit_intent_recorded=true\n";
    let mut workers = Vec::new();
    for n in 2..=15 {
        let session = make_session(&root.0, n, "host");
        let observer = acquire_observer_lock(&session).unwrap();
        workers.push((session, observer));
    }
    std::thread::scope(|scope| {
        for (session, observer) in workers {
            scope.spawn(move || finish_session(&session, report, observer).unwrap());
        }
    });
    assert!(incident.join("panic-0.txt").exists());
    let mut routine = 0;
    for entry in std::fs::read_dir(&root.0).unwrap().flatten() {
        let dir = entry.path();
        if dir != incident {
            assert_eq!(
                std::fs::read_to_string(dir.join("exit.txt")).unwrap(),
                report
            );
            assert!(!observer_is_active(&dir));
            routine += 1;
        }
    }
    assert_eq!(routine, RETAIN_SESSIONS);
}

#[test]
fn retention_skips_sessions_with_active_observer_lock() {
    let root = TestDir::new("observer-lock");
    let locked_session = make_session(&root.0, 1, "host");
    std::fs::write(
        locked_session.join("exit.txt"),
        "exit_code=0x00000000\nexit_intent_recorded=true\n",
    )
    .unwrap();
    let observer_lock = acquire_observer_lock(&locked_session).unwrap();
    assert!(observer_is_active(&locked_session));

    for number in 2..=12 {
        let session = make_session(&root.0, number, "host");
        std::fs::write(
            session.join("exit.txt"),
            "exit_code=0x00000000\nexit_intent_recorded=true\n",
        )
        .unwrap();
    }

    prune(&root.0).unwrap();
    assert!(
        locked_session.join("identity.json").exists(),
        "an active observer lock must protect the session from pruning"
    );
    drop(observer_lock);
    assert!(!observer_is_active(&locked_session));
    prune(&root.0).unwrap();
    assert!(!locked_session.exists());
}

#[test]
fn remove_session_preserves_directory_if_unfamiliar_file_appears_before_unlink() {
    let root = TestDir::new("unfamiliar-recheck");
    let session = make_session(&root.0, 1, "host");
    std::fs::write(
        session.join("exit.txt"),
        "exit_code=0x00000000\nexit_intent_recorded=true\n",
    )
    .unwrap();
    std::fs::write(session.join("user-note.txt"), "important").unwrap();

    remove_session(&session, &root.0).unwrap();
    assert!(session.join("user-note.txt").exists());
    assert!(session.join("identity.json").exists());
}

#[test]
fn isolated_state_root_never_triggers_production_legacy_dump_cleanup() {
    let root = TestDir::new("isolated-legacy");
    let legacy = root.0.join("crash-dumps");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("old.dmp"), b"dump").unwrap();

    assert!(
        !crate::crash_report::should_cleanup_legacy_dumps(Some(&root.0)),
        "isolated runs must never clean production legacy dumps"
    );
    assert!(crate::crash_report::should_cleanup_legacy_dumps(None));
    assert!(legacy.join("old.dmp").exists());
}
