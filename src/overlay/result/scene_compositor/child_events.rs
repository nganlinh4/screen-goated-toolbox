use super::super::protocol::ChildEvent;
use super::topology;
use crate::overlay::renderer_supervisor::frames;
use std::sync::LazyLock;

static EVENT_TX: LazyLock<std::sync::mpsc::SyncSender<ChildEvent>> = LazyLock::new(|| {
    let (tx, rx) = std::sync::mpsc::sync_channel::<ChildEvent>(512);
    crate::bg_thread::spawn_named("result-child-events".to_string(), move || {
        while let Ok(event) = rx.recv() {
            if frames::emit(&event).is_err() {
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
    let _ = frames::emit(&event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::compositor_renderer::StartupFailure;
    use crate::overlay::result::scene_compositor::source_image::RenderResult;

    #[test]
    fn buffered_events_flush_individually_across_large_payloads_and_diagnostics() {
        let events = [
            ChildEvent::Heartbeat,
            ChildEvent::SourceImageReady {
                result: RenderResult {
                    id: 7,
                    token: 11,
                    png: Some("abcd".repeat(32_768)),
                    error: None,
                },
            },
            ChildEvent::StartupFailure {
                failure: StartupFailure {
                    stage: "initializing".into(),
                    hresult: Some(0x8007_00AA),
                    slot: 2,
                    software_rendering: false,
                    runtime_version: None,
                    message: "unavailable\nretry".into(),
                },
            },
        ];
        let mut pipe = std::io::BufWriter::with_capacity(256, Vec::new());
        for event in events {
            let before = pipe.get_ref().len();
            frames::write_to(&mut pipe, &event).unwrap();
            assert!(pipe.buffer().is_empty());
            let frame = &pipe.get_ref()[before..];
            assert_eq!(
                frame,
                format!("{}\n", serde_json::to_string(&event).unwrap()).as_bytes()
            );
            assert_eq!(serde_json::from_slice::<ChildEvent>(frame).unwrap(), event);
        }
    }
}
