use super::*;
use serde_json::json;

fn window(key: isize) -> HWND {
    HWND(std::ptr::without_provenance_mut(key as usize))
}

fn enqueue(state: &mut PreviewState, key: isize, id: &str) -> Result<(), String> {
    state.enqueue(window(key), 0, id.into(), String::new(), None, || Ok(()))
}

fn finish(state: &mut PreviewState, request: PreviewRequest) -> bool {
    state.complete(
        request.hwnd.as_isize(),
        request.generation,
        PendingReply::new(request.id, None),
    )
}

#[test]
fn a_slow_window_reserves_every_slot_until_delivery() {
    let mut state = PreviewState::default();
    state.register(1);
    for i in 0..MAX_PENDING_PREVIEWS {
        enqueue(
            &mut state,
            1,
            &format!("{i:02}{}", "\0".repeat(MAX_REPLY_ID_BYTES - 2)),
        )
        .unwrap();
    }
    let mut processing: Vec<_> = state.queue.drain(..).collect();
    assert!(enqueue(&mut state, 1, "still decoding").is_err());
    let last = processing.pop().unwrap();
    for (index, request) in processing.into_iter().enumerate() {
        assert_eq!(finish(&mut state, request), index == 0);
    }
    assert!(enqueue(&mut state, 1, "waiting for UI").is_err());
    assert!(state.targets[&1].replies.bytes <= MAX_PENDING_REPLY_BYTES);
    let replies = state.take(1);
    assert_eq!(replies.len(), MAX_PENDING_PREVIEWS - 1);
    for (index, reply) in replies.iter().enumerate() {
        let id = format!("{index:02}{}", "\0".repeat(MAX_REPLY_ID_BYTES - 2));
        assert_eq!(reply.script, unavailable(&id));
    }
    assert_eq!(state.targets[&1].outstanding, 1);
    assert!(finish(&mut state, last));
    assert_eq!(state.take(1).len(), 1);
    assert_eq!(state.targets[&1].outstanding, 0);
    enqueue(&mut state, 1, "ready").unwrap();
}

#[test]
fn a_late_worker_and_failed_notification_cannot_remove_a_replacement_window() {
    let mut state = PreviewState::default();
    state.register(1);
    state.register(2);
    enqueue(&mut state, 1, "decoding").unwrap();
    enqueue(&mut state, 1, "waiting").unwrap();
    enqueue(&mut state, 2, "other").unwrap();
    let old = state.queue.pop_front().unwrap();
    let generation = old.generation;
    state.register(1);
    enqueue(&mut state, 1, "new").unwrap();
    assert!(!finish(&mut state, old));
    state.notification_failed(1, generation);
    assert_eq!(state.queue.len(), 2);
    let other = state.queue.pop_front().unwrap();
    assert!(finish(&mut state, other));
    let new = state.queue.pop_front().unwrap();
    assert!(finish(&mut state, new));
    state.notification_failed(1, generation);
    assert_eq!(state.take(1)[0].script, unavailable("new"));
    assert_eq!(state.take(2)[0].script, unavailable("other"));
    enqueue(&mut state, 1, "waiting").unwrap();
    state.notification_failed(1, state.targets[&1].generation);
    assert!(state.queue.is_empty());
    assert!(enqueue(&mut state, 1, "closed").is_err());
    enqueue(&mut state, 2, "ok").unwrap();
}

#[test]
fn pressure_keeps_every_id_and_degrades_oldest_images_first() {
    let mut bucket = ReplyBucket::default();
    for id in 0..8 {
        let reply = PendingReply::new(id.to_string(), Some(json!({"dataUrl": "x".repeat(1024)})));
        bucket.push(reply, 4_096);
        assert!(bucket.bytes <= 4_096);
        assert_eq!(
            bucket.bytes,
            bucket
                .scripts
                .iter()
                .map(PendingReply::bytes)
                .sum::<usize>()
        );
    }
    assert_eq!(bucket.scripts.len(), 8);
    for (id, reply) in bucket.scripts.iter().enumerate() {
        assert!(reply.script.contains(&format!("\"id\":\"{id}\"")));
    }
    assert_eq!(bucket.scripts[0].script, unavailable("0"));
    assert!(bucket.scripts[7].script.contains("dataUrl"));
}

#[test]
fn rejected_requests_never_reserve_a_slot() {
    let mut state = PreviewState::default();
    state.register(1);
    state.register(2);
    assert!(enqueue(&mut state, 1, &"x".repeat(MAX_REPLY_ID_BYTES + 1)).is_err());
    assert!(
        state
            .enqueue(
                window(1),
                0,
                "id".into(),
                "x".repeat(MAX_PATH_BYTES + 1),
                None,
                || Ok(())
            )
            .is_err()
    );
    for i in 0..MAX_PENDING_PREVIEWS {
        enqueue(&mut state, 2, &i.to_string()).unwrap();
    }
    assert!(enqueue(&mut state, 1, "full").is_err());
    assert_eq!(state.targets[&1].outstanding, 0);
    state.unregister(2);
    enqueue(&mut state, 1, "retry").unwrap();
}

#[test]
fn a_start_failure_never_strands_work_or_wastes_a_warm_worker() {
    fn fail() -> std::io::Result<()> {
        Err(std::io::Error::other("worker unavailable"))
    }

    let mut state = PreviewState::default();
    state.register(1);
    assert!(
        state
            .enqueue(window(1), 0, "first".into(), String::new(), None, fail)
            .is_err()
    );
    assert!(state.queue.is_empty());
    assert_eq!(state.targets[&1].outstanding, 0);
    enqueue(&mut state, 1, "retry").unwrap();
    assert_eq!(state.workers, 1);
    state
        .enqueue(window(1), 0, "burst".into(), String::new(), None, fail)
        .unwrap();
    assert_eq!(state.workers, 1);
    assert_eq!(state.queue.len(), 2);
    state.queue.clear();
    state.waiting = 1;
    enqueue(&mut state, 1, "idle").unwrap();
    assert_eq!(state.workers, 1);
    enqueue(&mut state, 1, "second").unwrap();
    assert_eq!(state.workers, PREVIEW_WORKERS);
}
