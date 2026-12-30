use super::child::{CARDS, SceneSnapshot};
use super::protocol::{HostCommand, SceneCard};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) fn apply(command: HostCommand) -> bool {
    apply_to(
        command,
        &CARDS,
        super::button_input::cancel_removed_card,
        super::button_input::cancel_missing_cards,
    )
}

fn apply_to(
    command: HostCommand,
    state: &Mutex<SceneSnapshot>,
    cancel_removed: impl FnOnce(isize),
    cancel_missing: impl FnOnce(&HashMap<isize, SceneCard>),
) -> bool {
    if let HostCommand::Remove { id } = command {
        // Cancellation can call native APIs that dispatch nested UI messages.
        // Preserve its original ordering before the card is removed.
        cancel_removed(id);
        Arc::make_mut(&mut state.lock().unwrap()).remove(&id);
        return true;
    }
    if let HostCommand::Snapshot { cards } = command {
        let snapshot = Arc::new(cards.into_iter().map(|card| (card.id, card)).collect());
        *state.lock().unwrap() = Arc::clone(&snapshot);
        cancel_missing(&snapshot);
        return true;
    }
    if let HostCommand::Processing { effects } = command {
        super::processing::apply(&effects);
        return true;
    }
    let streaming = matches!(command, HostCommand::Stream { .. });
    let mut current = state.lock().unwrap();
    match command {
        HostCommand::Upsert { card } => {
            Arc::make_mut(&mut current).insert(card.id, card);
        }
        HostCommand::UpsertBatch { cards } => {
            Arc::make_mut(&mut current).extend(cards.into_iter().map(|card| (card.id, card)));
        }
        HostCommand::Stream { card: update } | HostCommand::Finalize { card: update } => {
            if let Some(card) = Arc::make_mut(&mut current).get_mut(&update.id) {
                card.body = update.body;
                card.document = update.document;
                card.refining = update.refining;
                card.navigation_loading = update.navigation_loading;
                card.background = update.background;
                card.opacity = update.opacity;
                card.visible = update.visible;
                card.streaming_enabled = update.streaming_enabled;
                card.streaming = streaming;
                card.controls = update.controls;
            }
        }
        HostCommand::Geometry { cards } => {
            apply_geometry(Arc::make_mut(&mut current), cards);
        }
        HostCommand::DragSettled { gesture_id, cards } => {
            if !super::button_input::settle_drag(gesture_id) {
                return false;
            }
            apply_geometry(Arc::make_mut(&mut current), cards);
        }
        HostCommand::Controls { cards } => {
            let state = Arc::make_mut(&mut current);
            for update in cards {
                if let Some(card) = state.get_mut(&update.id) {
                    card.controls = update.controls;
                }
            }
        }
        HostCommand::Theme { theme } => {
            let state = Arc::make_mut(&mut current);
            for appearance in theme.cards {
                if let Some(card) = state.get_mut(&appearance.id) {
                    card.background = appearance.background;
                }
            }
        }
        HostCommand::Raise { id, stack_order } => {
            if let Some(card) = Arc::make_mut(&mut current).get_mut(&id) {
                card.stack_order = stack_order;
            }
        }
        HostCommand::Snapshot { .. }
        | HostCommand::Remove { .. }
        | HostCommand::Processing { .. } => unreachable!(),
        HostCommand::CaptureExclusion { .. }
        | HostCommand::SourceImage { .. }
        | HostCommand::SourceImageStatus { .. }
        | HostCommand::ExternalDrag { .. }
        | HostCommand::Opacity { .. }
        | HostCommand::RefineText { .. }
        | HostCommand::Locale { .. }
        | HostCommand::ApplyRevision { .. }
        | HostCommand::Shutdown => {}
    }
    true
}

fn apply_geometry(
    cards: &mut HashMap<isize, SceneCard>,
    updates: Vec<super::protocol::SceneGeometry>,
) {
    for update in updates {
        if let Some(card) = cards.get_mut(&update.id) {
            card.rect = update.rect;
            card.control_rect = update.control_rect;
            card.visible = update.visible;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: isize) -> SceneCard {
        serde_json::from_value(serde_json::json!({
            "id": id, "rect": {"x": 0, "y": 0, "width": 10, "height": 10},
            "body": "result", "document": null, "refining": false,
            "background": "#fff", "opacity": 100, "visible": true
        }))
        .unwrap()
    }

    fn populated_state(count: isize) -> Mutex<SceneSnapshot> {
        let cards = (1..=count)
            .map(|id| {
                let mut item = card(id);
                item.body = "x".repeat(64 * 1024);
                item.document = Some("<p>sample</p>".repeat(4 * 1024));
                item.backdrop_data_url = Some("b".repeat(128 * 1024));
                (id, item)
            })
            .collect();
        Mutex::new(Arc::new(cards))
    }

    #[test]
    #[ignore = "local timing of native scene snapshots"]
    fn measure_scene_snapshots() {
        for count in [1, 12] {
            let state = populated_state(count);
            let begin = std::time::Instant::now();
            let mut seen = 0;
            for _ in 0..64 {
                let frame = std::hint::black_box(state.lock().unwrap().clone());
                seen += frame.values().filter(|entry| entry.visible).count();
            }
            let ns = (begin.elapsed() / 64).as_nanos();
            assert_eq!(seen, 64 * count as usize);
            println!("scene_snapshot {count} {ns}");
        }
    }

    #[test]
    fn native_scene_reads_share_large_immutable_card_buffers() {
        let state = populated_state(2);
        let frame = state.lock().unwrap().clone();
        let current = state.lock().unwrap();
        for (id, card) in frame.iter() {
            assert!(std::ptr::eq(card.body.as_ptr(), current[id].body.as_ptr()));
            assert!(std::ptr::eq(
                card.document.as_ref().unwrap().as_ptr(),
                current[id].document.as_ref().unwrap().as_ptr()
            ));
        }
    }

    #[test]
    fn reentrant_reader_keeps_its_frame_and_update_moves_the_new_body() {
        let state = populated_state(2);
        let frame = state.lock().unwrap().clone();
        let mut replacement = card(1);
        replacement.body = "next".repeat(1024);
        let body_ptr = replacement.body.as_ptr();
        assert!(apply_to(
            HostCommand::Upsert { card: replacement },
            &state,
            |_| unreachable!(),
            |_| unreachable!()
        ));
        let current = state.lock().unwrap();
        assert_ne!(frame[&1].body, current[&1].body);
        assert_eq!(frame[&2], current[&2]);
        assert_eq!(body_ptr, current[&1].body.as_ptr());
    }

    #[test]
    fn removed_card_cancellation_runs_unlocked_before_removal() {
        let state = Mutex::new(Arc::new(HashMap::from([(7, card(7))])));
        assert!(apply_to(
            HostCommand::Remove { id: 7 },
            &state,
            |id| {
                let during = state
                    .try_lock()
                    .expect("cancellation must not hold the card lock");
                assert!(during.contains_key(&id));
            },
            |_| panic!("unexpected snapshot callback")
        ));
        assert!(!state.lock().unwrap().contains_key(&7));
    }

    #[test]
    fn snapshot_cancellation_runs_unlocked_after_snapshot_is_installed() {
        let state = Mutex::new(Arc::new(HashMap::from([(7, card(7))])));
        assert!(apply_to(
            HostCommand::Snapshot {
                cards: vec![card(8)]
            },
            &state,
            |_| panic!("unexpected removal callback"),
            |snapshot| {
                let during = state
                    .try_lock()
                    .expect("cancellation must not hold the card lock");
                assert_eq!(
                    during.keys().collect::<Vec<_>>(),
                    snapshot.keys().collect::<Vec<_>>()
                );
                assert!(during.contains_key(&8));
                assert!(!during.contains_key(&7));
            }
        ));
    }
}
