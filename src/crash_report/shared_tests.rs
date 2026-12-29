use super::*;
use std::collections::BTreeSet;

#[test]
fn one_observer_survives_host_and_renderer_job_exit() {
    let root = TestRoot::new();
    let mut host = ChildGuard(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "crash_report::tests::shared::host",
                "--ignored",
                "--nocapture",
            ])
            .env("SGT_RUNTIME_STATE_ROOT", &root.0)
            .env("SGT_TEST_SHARED_OBSERVER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_until(|| root.0.join("ready").exists());
    let reports = std::fs::read_dir(root.reports())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(reports.len(), 3);
    host.0.kill().unwrap();
    let host_id = host.0.id();
    host.0.wait().unwrap();
    let mut observers = BTreeSet::new();
    let mut hashes = BTreeSet::new();
    for dir in reports {
        let exit = dir.join("exit.txt");
        wait_until(|| exit.is_file());
        let report = std::fs::read_to_string(exit).unwrap();
        if !report.contains("role=host ") {
            assert_dump(&dir.join("panic.dmp"), None);
        }
        assert!(report.contains("exit_intent_recorded=false"));
        assert!(!dir.join("observer-error.txt").exists());
        let observer = report
            .lines()
            .find_map(|s| s.strip_prefix("observer_pid="))
            .unwrap();
        let id = observer.parse::<u32>().unwrap();
        assert_ne!(id, host_id);
        observers.insert(id);
        let hash = report
            .split_whitespace()
            .find_map(|s| s.strip_prefix("sha256="))
            .unwrap();
        assert_eq!(hash.len(), 64);
        hashes.insert(hash.to_owned());
    }
    assert_eq!(hashes.len(), 1);
    assert_eq!(observers.len(), 1);
}

#[test]
fn a_renderer_without_a_host_observer_keeps_its_own_reports() {
    let root = TestRoot::new();
    let mut child = ChildGuard(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "crash_report::tests::shared::renderer",
                "--ignored",
                "--nocapture",
            ])
            .env("SGT_RUNTIME_STATE_ROOT", &root.0)
            .env("SGT_TEST_RENDERER_ROLE", "result-compositor")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_until(|| root.0.join("result-compositor").exists());
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let dir = std::fs::read_dir(root.reports())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    wait_until(|| dir.join("exit.txt").exists());
    assert_dump(&dir.join("panic.dmp"), None);
    assert!(
        std::fs::read_to_string(dir.join("exit.txt"))
            .unwrap()
            .contains("observer_pid=")
    );
}

#[test]
#[ignore = "isolated diagnostic group host"]
fn host() {
    if std::env::var_os("SGT_TEST_SHARED_OBSERVER").is_none() {
        return;
    }
    let root = crate::paths::runtime_state_root().unwrap();
    assert!(REPORTER.set(prepare().unwrap()).is_ok());
    let mut children = Vec::new();
    for role in ["result-compositor", "status-compositor"] {
        let mut cmd = crate::process_job::HelperCommand::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "crash_report::tests::shared::renderer",
            "--ignored",
            "--nocapture",
        ])
        .env("SGT_TEST_RENDERER_ROLE", role)
        .env("SGT_RUNTIME_STATE_ROOT", &root)
        .stdout_null()
        .stderr_null();
        let child = crate::overlay::compositor_process::spawn_renderer(&mut cmd, ()).unwrap();
        child.resume().unwrap();
        children.push(child);
    }
    for role in ["result-compositor", "status-compositor"] {
        wait_until(|| root.join(role).exists());
    }
    std::fs::write(root.join("ready"), b"").unwrap();
    loop {
        std::thread::park();
    }
}

#[test]
#[ignore = "isolated diagnostic renderer"]
fn renderer() {
    let Ok(role) = std::env::var("SGT_TEST_RENDERER_ROLE") else {
        return;
    };
    assert!(matches!(
        role.as_str(),
        "result-compositor" | "status-compositor"
    ));
    let mut identity = storage::Identity::current().unwrap();
    identity.role = role;
    let dir = storage::create_session(&identity).unwrap();
    let client = monitor::start(&identity, &dir).unwrap();
    client.request_dump(0);
    let root = crate::paths::runtime_state_root().unwrap();
    std::fs::write(root.join(identity.role), b"").unwrap();
    loop {
        std::thread::park();
    }
}
