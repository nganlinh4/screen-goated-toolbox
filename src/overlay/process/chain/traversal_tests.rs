use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use super::super::AutoPasteDestination;
use super::super::observer::{ChainObserver, observe};
use super::{ChainStepRequest, run_chain_step};
use crate::config::{Config, ProcessingBlock};
use crate::overlay::result::{ChainCancelToken, RefineContext};
use windows::Win32::Foundation::RECT;

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct Visits(mpsc::Sender<(usize, AutoPasteDestination)>);

impl ChainObserver for Visits {
    fn entered(&self, step: usize, destination: AutoPasteDestination) {
        let _ = self.0.send((step, destination));
    }
}

#[test]
fn first_processing_node_depends_on_path_not_disconnected_drafts() {
    let blocks = ["input_adapter", "text", "image", "text"].map(|kind| ProcessingBlock {
        block_type: kind.into(),
        ..Default::default()
    });
    assert!(super::super::path_state::first_processing_in_path(
        &blocks,
        &[0, 2]
    ));
    assert!(!super::super::path_state::first_processing_in_path(
        &blocks,
        &[0, 2, 3]
    ));
    assert!(!super::super::path_state::first_processing_in_path(
        &blocks,
        &[99, 2]
    ));
}

#[test]
fn cycle_and_invalid_edges_stop_before_execution_but_branches_can_rejoin() {
    exercise_branches(AutoPasteDestination::External(None));
}

#[test]
fn forked_and_rejoined_steps_keep_the_request_destination() {
    use crate::win_types::SendHwnd;
    use windows::Win32::Foundation::HWND;
    let window = SendHwnd(HWND(17_usize as *mut std::ffi::c_void));
    for destination in [
        AutoPasteDestination::External(Some(window)),
        AutoPasteDestination::TextInput(41),
        AutoPasteDestination::Refine(window, 53),
    ] {
        exercise_branches(destination);
    }
}

fn assert_destination(actual: AutoPasteDestination, expected: AutoPasteDestination) {
    match (actual, expected) {
        (AutoPasteDestination::External(actual), AutoPasteDestination::External(expected)) => {
            assert_eq!(
                actual.map(|window| window.as_isize()),
                expected.map(|window| window.as_isize())
            )
        }
        (AutoPasteDestination::TextInput(actual), AutoPasteDestination::TextInput(expected)) => {
            assert_eq!(actual, expected)
        }
        (
            AutoPasteDestination::Refine(window, session),
            AutoPasteDestination::Refine(expected_window, expected_session),
        ) => {
            assert_eq!(window.as_isize(), expected_window.as_isize());
            assert_eq!(session, expected_session);
        }
        _ => panic!("A chain redirected its destination: {actual:?}, expected {expected:?}"),
    }
}

/// Starting at 1 avoids app/global-state access; adapters are invisible and
/// do not call providers or touch user data. Real branch threads and the
/// actual step-entry guard are exercised.
fn request(
    chain_id: &str,
    block_count: usize,
    connections: Vec<(usize, usize)>,
    destination: AutoPasteDestination,
) -> ChainStepRequest {
    let adapter = ProcessingBlock {
        block_type: "input_adapter".to_string(),
        show_overlay: false,
        ..Default::default()
    };
    ChainStepRequest {
        block_idx: 1,
        input_text: "input".to_string(),
        current_rect: RECT::default(),
        reserved_rect: None,
        blocks: vec![adapter; block_count],
        connections,
        graph_explicit: true,
        config: Config::default(),
        parent_hwnd: Arc::new(Mutex::new(None)),
        context: RefineContext::None,
        skip_execution: false,
        preprocessed_audio: None,
        visited_blocks: Vec::new(),
        processing_indicator_hwnd: None,
        cancel_token: ChainCancelToken::new(),
        preset_id: String::new(),
        disable_auto_paste: true,
        auto_paste_destination: destination,
        chain_id: chain_id.to_string(),
        input_hwnd_refocus: None,
    }
}

fn exercise_branches(destination: AutoPasteDestination) {
    let chain_id = format!("traversal-test-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
    let (tx, rx) = mpsc::channel();
    let _observation = observe(&chain_id, Arc::new(Visits(tx)));
    let request = request(
        &chain_id,
        5,
        vec![(1, 2), (1, 3), (2, 4), (3, 4), (4, 1), (4, 4), (4, 99)],
        destination,
    );
    let (finished_tx, finished_rx) = mpsc::channel();
    std::thread::spawn(move || {
        run_chain_step(request);
        let _ = finished_tx.send(());
    });
    finished_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut visited = Vec::new();
    for _ in 0..5 {
        let (index, actual_destination) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_destination(actual_destination, destination);
        visited.push(index);
    }
    visited.sort_unstable();
    assert_eq!(visited, [1, 2, 3, 4, 4]);
    // Give sibling branches enough time to reach their rejected edges.
    assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
}

/// Holds each branch until all of them are running.
struct Meeting(mpsc::Sender<usize>, std::sync::Barrier);

impl ChainObserver for Meeting {
    fn entered(&self, step: usize, _destination: AutoPasteDestination) {
        if step > 1 {
            self.1.wait();
            let _ = self.0.send(step);
        }
    }
}

#[test]
fn forked_steps_run_at_the_same_time() {
    let chain_id = format!("fork-test-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
    let (tx, rx) = mpsc::channel();
    let meeting = Meeting(tx, std::sync::Barrier::new(4));
    let _observation = observe(&chain_id, Arc::new(meeting));
    let request = request(
        &chain_id,
        6,
        vec![(1, 2), (1, 3), (1, 4), (1, 5)],
        AutoPasteDestination::External(None),
    );
    let started = std::time::Instant::now();
    std::thread::spawn(move || run_chain_step(request));
    let mut met: Vec<_> = (0..4)
        .map(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap())
        .collect();
    println!("four branches met after {:?}", started.elapsed());
    met.sort_unstable();
    assert_eq!(met, [2, 3, 4, 5]);
}
