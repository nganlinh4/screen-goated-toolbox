//! Timings for the actual Library panel in a disposable profile. Keep input
//! and output checks outside the measured render calls.
use super::render_history_panel;
use crate::gui::{locale::LocaleText, test_support, theme::AppTheme};
use crate::history::HistoryManager;
use eframe::egui;
use std::time::Instant;

#[test]
#[ignore = "isolated Library layout and search workload"]
fn measure_library_search() {
    crate::paths::runtime_state_root().expect("isolated profile");
    let tmp = crate::paths::TestTempDir::new("library-search");
    let body = "A line with mixed case. Chữ hoa và chữ thường. 日本語 한글 İ ΣΣ\n".repeat(64);
    let items: Vec<_> = (0..50)
        .map(|i| {
            serde_json::json!({
                "id":i,
                "timestamp":format!("12:{i:02}"),
                "item_type":"Text",
                "text":format!("Entry {i:02}\n{body}"),
                "media_path":""
            })
        })
        .collect();
    let path = tmp.join("history.json");
    let data = serde_json::to_vec(&items).unwrap();
    std::fs::write(&path, &data).unwrap();
    let history = HistoryManager::for_preview(&tmp);
    let ctx = egui::Context::default();
    crate::gui::configure_fonts(&ctx);
    AppTheme::apply_global_style(&ctx, false);
    let text = LocaleText::get("en");
    let frame = |query: &str, expected: Option<&str>| {
        let mut value = query.to_owned();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400., 600.),
            )),
            ..Default::default()
        };
        let start = Instant::now();
        let output = test_support::run_ui(&ctx, input, |ui| {
            render_history_panel(ui, &history, &mut value, &text, 600.)
        });
        let elapsed = start.elapsed().as_nanos();
        let labels = test_support::painted_labels(&output);
        assert!(labels.iter().any(|(s, _)| s == "50"));
        if let Some(expected) = expected {
            assert!(
                labels
                    .iter()
                    .any(|(s, _)| s.starts_with(expected) && s.contains('\n')),
                "missing {expected} for {query:?}"
            );
        } else {
            assert!(
                labels
                    .iter()
                    .any(|(s, _)| s == text.workspace.history_empty)
            );
        }
        elapsed
    };
    let open = frame("", Some("Entry 00"));
    let mut typing = 0;
    for q in [
        "e", "en", "ent", "entr", "entry", "Entry ", "Entry 0", "Entry 00",
    ] {
        typing += frame(q, Some("Entry 00"));
    }
    typing += frame("Entry 007", None);
    typing += frame("12:49", Some("Entry 49"));
    typing += frame("Chữ", Some("Entry 00"));
    typing += frame("", Some("Entry 00"));
    let steady: u128 = (0..12).map(|_| frame("", Some("Entry 00"))).sum();
    println!("library_ns open={open} typing={typing} steady={steady}");
    assert!(!history.persistence_failed());
    assert_eq!(std::fs::read(&path).unwrap(), data);
}
