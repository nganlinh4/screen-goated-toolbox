use super::state::WINDOW_STATES;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;
use windows::Win32::Foundation::HWND;

const MAX_ACTIVE_TRACES: usize = 512;

struct Trace {
    started: Instant,
    phases: HashMap<&'static str, f64>,
    window_phases: HashMap<&'static str, HashSet<isize>>,
    expected_final_cells: Option<usize>,
    pixel_generation: u64,
}

static TRACES: LazyLock<Mutex<HashMap<String, Trace>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static LOGICAL_SCENE_TRACES: LazyLock<Mutex<HashMap<isize, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn begin(trace_id: &str) {
    let mut traces = TRACES.lock().unwrap();
    if traces.len() >= MAX_ACTIVE_TRACES {
        let mut oldest: Vec<_> = traces
            .iter()
            .map(|(id, trace)| (id.clone(), trace.started))
            .collect();
        oldest.sort_unstable_by_key(|(_, started)| *started);
        for (id, _) in oldest.into_iter().take(MAX_ACTIVE_TRACES / 4) {
            traces.remove(&id);
        }
    }
    traces.insert(
        trace_id.to_string(),
        Trace {
            started: Instant::now(),
            phases: HashMap::new(),
            window_phases: HashMap::new(),
            expected_final_cells: None,
            pixel_generation: 0,
        },
    );
    drop(traces);
    mark(trace_id, "input_committed");
}

pub(crate) fn mark(trace_id: &str, phase: &'static str) {
    let elapsed_ms = {
        let mut traces = TRACES.lock().unwrap();
        let Some(trace) = traces.get_mut(trace_id) else {
            return;
        };
        if trace.phases.contains_key(phase) {
            return;
        }
        let elapsed_ms = trace.started.elapsed().as_secs_f64() * 1000.0;
        trace.phases.insert(phase, elapsed_ms);
        elapsed_ms
    };
    if matches!(
        phase,
        "final_fit_completed" | "all_cells_settled" | "fit_timeout"
    ) {
        crate::log_info!("[OverlayPerf] trace={trace_id} phase={phase} elapsed_ms={elapsed_ms:.1}");
    } else {
        crate::log_trace!(
            "[OverlayPerf] trace={trace_id} phase={phase} elapsed_ms={elapsed_ms:.1}"
        );
    }
}

pub(crate) fn mark_window(hwnd: HWND, phase: &'static str) {
    mark_id(hwnd.0 as isize, phase);
}

pub(crate) fn bind_logical_scene_ids(ids: impl IntoIterator<Item = isize>, trace_id: &str) {
    let mut bindings = LOGICAL_SCENE_TRACES.lock().unwrap();
    for id in ids {
        bindings.insert(id, trace_id.to_string());
    }
}

pub(crate) fn unbind_logical_scene_ids(ids: impl IntoIterator<Item = isize>) {
    let mut bindings = LOGICAL_SCENE_TRACES.lock().unwrap();
    for id in ids {
        bindings.remove(&id);
    }
}

pub(crate) fn mark_id(id: isize, phase: &'static str) {
    let trace_id = trace_id_for_id(id);
    if let Some(trace_id) = trace_id {
        mark(&trace_id, phase);
    }
}

fn mark_id_after(id: isize, phase: &'static str, prerequisite: &'static str) {
    let trace_id = trace_id_for_id(id);
    let Some(trace_id) = trace_id else {
        return;
    };
    if record_window_phase_after(&trace_id, id, phase, prerequisite) {
        mark(&trace_id, phase);
        if phase == "final_painted" {
            mark_scene_settled(&trace_id);
        }
    }
}

pub(crate) fn expect_final_cells(trace_id: &str, count: usize) {
    if let Some(trace) = TRACES.lock().unwrap().get_mut(trace_id) {
        trace.expected_final_cells = Some(count);
    }
    mark_scene_settled(trace_id);
}

fn mark_scene_settled(trace_id: &str) {
    let complete = TRACES.lock().unwrap().get(trace_id).is_some_and(|trace| {
        trace.expected_final_cells.is_some_and(|expected| {
            trace
                .window_phases
                .get("final_painted")
                .map_or(0, HashSet::len)
                >= expected
        })
    });
    if complete {
        mark(trace_id, "all_cells_settled");
    }
}

fn trace_id_for_id(id: isize) -> Option<String> {
    let native_trace = WINDOW_STATES
        .lock()
        .unwrap()
        .get(&id)
        .and_then(|state| state.latency_trace_id.clone());
    native_trace.or_else(|| LOGICAL_SCENE_TRACES.lock().unwrap().get(&id).cloned())
}

fn record_window_phase_after(
    trace_id: &str,
    id: isize,
    phase: &'static str,
    prerequisite: &'static str,
) -> bool {
    let mut traces = TRACES.lock().unwrap();
    let Some(trace) = traces.get_mut(trace_id) else {
        return false;
    };
    if !trace.phases.contains_key(prerequisite) {
        return false;
    }
    trace.window_phases.entry(phase).or_default().insert(id)
}

pub(crate) fn mark_card_phase(
    id: isize,
    phase: &str,
    payload_len: usize,
    text_len: usize,
    generation: u64,
) {
    let has_content = text_len > 0 || payload_len > 0;
    let trace_phase = match phase {
        "document_load_requested" => Some("document_load_requested"),
        "document_loaded" => Some("document_loaded"),
        "interactive_document_alive" => Some("interactive_document_alive"),
        "interactive_surface_visible" => Some("interactive_surface_visible"),
        "interactive_pixels_visible" => {
            if let Some(trace_id) = trace_id_for_id(id) {
                // Keep the first-paint timestamp, but require a new proof after
                // every renderer replacement, even for an unchanged document.
                if let Some(trace) = TRACES.lock().unwrap().get_mut(&trace_id) {
                    trace.pixel_generation = trace.pixel_generation.max(generation);
                }
                mark(&trace_id, "interactive_pixels_visible");
            }
            None
        }
        "content_queued" => {
            if has_content {
                mark_id_after(id, "compositor_received", "provider_first_output");
            }
            None
        }
        "stream_applied" | "finalize_applied" => {
            if has_content {
                mark_id_after(id, "content_applied", "provider_first_output");
            }
            None
        }
        "stream_painted" => {
            if has_content {
                mark_id_after(id, "first_painted", "provider_first_output");
            }
            None
        }
        "final_painted" => {
            if has_content {
                mark_id_after(id, "first_painted", "provider_first_output");
                mark_id_after(id, "final_painted", "provider_first_output");
            }
            None
        }
        "final_fit_completed" => {
            mark_id_after(id, "final_fit_completed", "provider_first_output");
            None
        }
        "reveal_started" => Some("first_reveal_started"),
        "fit_timeout" => Some("fit_timeout"),
        _ => None,
    };
    if let Some(trace_phase) = trace_phase {
        mark_id(id, trace_phase);
    }
}

pub(crate) fn wait_for_phase(
    trace_id: &str,
    phase: &'static str,
    timeout: std::time::Duration,
) -> bool {
    wait_for_trace(trace_id, timeout, |trace| trace.phases.contains_key(phase))
}

pub(super) fn wait_for_pixels(
    trace_id: &str,
    generation: u64,
    timeout: std::time::Duration,
) -> bool {
    generation != 0
        && wait_for_trace(trace_id, timeout, |trace| {
            trace.pixel_generation == generation
        })
}

fn wait_for_trace(
    trace_id: &str,
    timeout: std::time::Duration,
    ready: impl Fn(&Trace) -> bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if TRACES.lock().unwrap().get(trace_id).is_some_and(&ready) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(any(debug_assertions, test))]
pub(crate) fn wait_for_window_phase_count(
    trace_id: &str,
    phase: &'static str,
    expected: usize,
    timeout: std::time::Duration,
) -> usize {
    let deadline = Instant::now() + timeout;
    loop {
        let count = TRACES
            .lock()
            .unwrap()
            .get(trace_id)
            .and_then(|trace| trace.window_phases.get(phase))
            .map_or(0, HashSet::len);
        if count >= expected || Instant::now() >= deadline {
            return count;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(debug_assertions)]
pub(crate) fn snapshot(trace_id: &str) -> Vec<(&'static str, f64)> {
    let mut phases = TRACES
        .lock()
        .unwrap()
        .get(trace_id)
        .map(|trace| {
            trace
                .phases
                .iter()
                .map(|(phase, elapsed_ms)| (*phase, *elapsed_ms))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    phases.sort_unstable_by(|left, right| left.1.total_cmp(&right.1));
    phases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_completion_waits_for_all_unique_cells_in_either_event_order() {
        for late_expectation in [false, true] {
            let trace_id = format!("latency-scene-complete:{late_expectation}");
            let ids = if late_expectation {
                [-901_241, -901_242]
            } else {
                [-901_243, -901_244]
            };
            begin(&trace_id);
            mark(&trace_id, "provider_first_output");
            bind_logical_scene_ids(ids, &trace_id);
            if !late_expectation {
                expect_final_cells(&trace_id, 2);
            }
            mark_card_phase(ids[0], "final_painted", 1, 1, 1);
            mark_card_phase(ids[0], "final_painted", 1, 1, 1);
            assert!(
                !TRACES.lock().unwrap()[&trace_id]
                    .phases
                    .contains_key("all_cells_settled")
            );
            mark_card_phase(ids[1], "final_painted", 1, 1, 1);
            if late_expectation {
                assert!(
                    !TRACES.lock().unwrap()[&trace_id]
                        .phases
                        .contains_key("all_cells_settled")
                );
                expect_final_cells(&trace_id, 2);
            }
            assert!(
                TRACES.lock().unwrap()[&trace_id]
                    .phases
                    .contains_key("all_cells_settled")
            );
            unbind_logical_scene_ids(ids);
        }
    }

    #[test]
    fn replacement_requires_its_own_pixels_and_preserves_first_paint() {
        let trace = "latency-pixel-replacement";
        let id = -901_245;
        begin(trace);
        bind_logical_scene_ids([id], trace);
        let seen = |generation| wait_for_pixels(trace, generation, std::time::Duration::ZERO);
        assert!(!seen(0));
        mark_card_phase(id, "interactive_pixels_visible", 0, 0, 1);
        let first = TRACES.lock().unwrap()[trace].phases["interactive_pixels_visible"];
        assert!(seen(1));
        mark_card_phase(id, "interactive_pixels_rejected", 0, 0, 2);
        assert!(!seen(2));
        mark_card_phase(id, "interactive_pixels_visible", 0, 0, 2);
        mark_card_phase(id, "interactive_pixels_visible", 0, 0, 1);
        assert!(seen(2));
        assert!(!seen(1));
        assert_eq!(
            TRACES.lock().unwrap()[trace].phases["interactive_pixels_visible"],
            first
        );
        unbind_logical_scene_ids([id]);
    }

    #[test]
    fn each_phase_is_recorded_only_once() {
        let trace_id = "latency-test:0";
        begin(trace_id);
        mark(trace_id, "provider_dispatch");
        mark(trace_id, "provider_dispatch");
        let traces = TRACES.lock().unwrap();
        let trace = traces.get(trace_id).unwrap();
        assert_eq!(trace.phases.len(), 2);
    }

    #[test]
    fn window_phase_counts_are_unique_per_result_window() {
        let trace_id = "latency-window-count-test:0";
        begin(trace_id);
        mark(trace_id, "provider_first_output");
        assert!(record_window_phase_after(
            trace_id,
            10,
            "final_painted",
            "provider_first_output"
        ));
        assert!(!record_window_phase_after(
            trace_id,
            10,
            "final_painted",
            "provider_first_output"
        ));
        assert!(record_window_phase_after(
            trace_id,
            11,
            "final_painted",
            "provider_first_output"
        ));
        assert_eq!(
            wait_for_window_phase_count(trace_id, "final_painted", 2, std::time::Duration::ZERO),
            2
        );
    }

    #[test]
    fn logical_scene_paint_is_attributed_to_its_owning_trace() {
        let trace_id = "latency-logical-scene-test:0";
        let logical_id = -901_234;
        begin(trace_id);
        mark(trace_id, "provider_first_output");
        bind_logical_scene_ids([logical_id], trace_id);

        mark_card_phase(logical_id, "final_painted", 1, 1, 1);

        assert!(wait_for_phase(
            trace_id,
            "first_painted",
            std::time::Duration::from_millis(1)
        ));
        assert_eq!(
            wait_for_window_phase_count(trace_id, "final_painted", 1, std::time::Duration::ZERO),
            1
        );
        unbind_logical_scene_ids([logical_id]);
        assert_eq!(trace_id_for_id(logical_id), None);
    }
}
