use super::super::protocol::ChildEvent;
use super::topology;
use std::io::Write;
use std::sync::LazyLock;

static EVENT_TX: LazyLock<std::sync::mpsc::SyncSender<ChildEvent>> = LazyLock::new(|| {
    let (tx, rx) = std::sync::mpsc::sync_channel::<ChildEvent>(512);
    std::thread::Builder::new()
        .name("result-child-events".to_string())
        .spawn(move || {
            let mut stdout = std::io::stdout();
            while let Ok(event) = rx.recv() {
                if let Ok(line) = serde_json::to_string(&event)
                    && writeln!(stdout, "{line}")
                        .and_then(|_| stdout.flush())
                        .is_err()
                {
                    crate::crash_report::exit(1, "renderer-event-output-failed");
                }
            }
        })
        .expect("event thread spawn");
    tx
});

pub(in super::super) fn emit_event(mut event: ChildEvent) {
    if let ChildEvent::ResizeFinished { rect, .. } = &mut event {
        let origin = topology::origin();
        let Some(x) = rect.x.checked_add(origin.x) else {
            crate::crash_report::exit(1, "renderer-coordinate-overflow");
        };
        let Some(y) = rect.y.checked_add(origin.y) else {
            crate::crash_report::exit(1, "renderer-coordinate-overflow");
        };
        rect.x = x;
        rect.y = y;
    }
    if EVENT_TX.try_send(event).is_err() {
        // Lost lifecycle events invalidate the input contract. Ending this owned
        // child removes its HWNDs and lets the parent supervisor resynchronize.
        crate::crash_report::exit(1, "renderer-event-queue-full");
    }
}

/// Synchronously flush a terminal startup diagnostic directly to stdout before
/// returning `Err` and exiting the child process.
pub(super) fn emit_startup_failure_sync(event: ChildEvent) {
    let mut stdout = std::io::stdout().lock();
    if let Ok(line) = serde_json::to_string(&event) {
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    }
}
