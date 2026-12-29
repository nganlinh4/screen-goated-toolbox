use super::*;

#[test]
fn history_prune_updates_the_visible_storage_total() {
    // The GUI context and history paths are process-wide. A fresh test process
    // gets its own disposable runtime root, even during a parallel test run.
    const CHILD: &str = "SGT_STORAGE_PRUNE_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let module = module_path!().split_once("::").unwrap().1;
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(format!(
                "{module}::history_prune_updates_the_visible_storage_total"
            ))
            .env_remove(crate::paths::RUNTIME_STATE_ROOT_ENV)
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    assert!(crate::paths::runtime_state_root().is_none());
    let mut ui = Preview::new("en", false, egui::vec2(1100.0, 780.0));
    ui.downloads = Some(Default::default());
    *crate::gui::GUI_CONTEXT.lock().unwrap() = Some(ui.ctx.clone());
    let history = crate::history::HistoryManager::new(ui.config.max_history_items);
    let wait = |ready: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !ready() {
            assert!(!history.persistence_failed());
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "worker timed out"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    history.save_audio(vec![0; 1_000_000], "oldest".into());
    for i in 0..10 {
        history.save_audio(vec![i; 100], format!("recent {i}"));
    }
    wait(&|| history.snapshot().len() == 11);
    ui.open();
    let state = ui
        .ctx
        .data(|data| data.get_temp::<Shared>(modal_id()).unwrap());
    let total = || state.lock().usage.as_ref().unwrap().total();
    wait(&|| !state.lock().busy);
    let before = total();
    let visible = ui.frame(vec![]);
    visible.position(&size(before));
    let start = egui::pos2(360.0, visible.position(ui.text.storage().library).y);
    let end = start - egui::vec2(120.0, 0.0);
    let mut press = click(start);
    press.pop();
    assert!(!ui.frame(press).changed);
    assert!(!ui.frame(vec![egui::Event::PointerMoved(end)]).changed);
    assert_eq!(history.snapshot().len(), 11);
    assert!(ui.frame(vec![click(end).pop().unwrap()]).changed);
    assert_eq!(ui.config.max_history_items, 10);

    // Require the writer notification itself, independent of the fallback timer.
    state.lock().measure_after = None;
    history.request_prune(ui.config.max_history_items);
    wait(&|| state.lock().measure_after.is_some());
    assert_eq!(history.snapshot().len(), 10);
    ui.frame(vec![]);
    wait(&|| !state.lock().busy);
    let after = total();
    assert!(before >= after + 1_000_000);
    ui.frame(vec![]).position(&size(after));
}
