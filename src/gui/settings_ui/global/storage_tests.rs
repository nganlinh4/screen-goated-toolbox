use super::*;
use crate::gui::test_support::painted_labels;

struct Frame {
    changed: bool,
    labels: Vec<(String, egui::Rect)>,
}

impl Frame {
    fn position(&self, label: &str) -> egui::Pos2 {
        self.labels
            .iter()
            .find(|(name, _)| name == label)
            .unwrap_or_else(|| panic!("missing label {label} in {:?}", self.labels))
            .1
            .center()
    }
}

fn frame(
    ctx: &egui::Context,
    config: &mut Config,
    text: &LocaleText,
    width: f32,
    events: Vec<egui::Event>,
) -> Frame {
    let state = Arc::new(Mutex::new(View {
        usage: Some(Arc::new(Usage::layout_fixture())),
        recorder_ready: true,
        cleaned: Some(Cleaned {
            skipped: true,
            ..Cleaned::default()
        }),
        ..View::default()
    }));
    let mut changed = false;
    let output = crate::gui::test_support::run_ui(
        ctx,
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 2000.0),
            )),
            events,
            ..Default::default()
        },
        |ui| {
            changed = body(ui, config, text, &mut false, &state);
        },
    );
    let labels = painted_labels(&output);
    for (label, rect) in &labels {
        assert!(
            rect.left() >= -1.0 && rect.right() <= width + 1.0,
            "width {width}, label {label} extends outside the panel at {rect:?}"
        );
    }
    Frame { changed, labels }
}

fn click(pos: egui::Pos2) -> Vec<egui::Event> {
    let mut events = vec![egui::Event::PointerMoved(pos)];
    for pressed in [true, false] {
        events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    events
}

#[test]
fn storage_measurements_coalesce_edits_and_wait_for_in_flight_scans() {
    let now = Instant::now();
    let mut view = View::default();
    assert_eq!(view.measurement_delay(now), None);
    view.edited(now, false);
    let later = now + Duration::from_millis(100);
    view.edited(later, false);
    assert_eq!(
        view.measurement_delay(later),
        Some(Duration::from_millis(350))
    );
    view.busy = true;
    let due = later + Duration::from_secs(2);
    assert_eq!(view.measurement_delay(due), None);
    view.busy = false;
    assert_eq!(view.measurement_delay(due), Some(Duration::ZERO));
    view.measure_after = None;
    assert_eq!(view.measurement_delay(due), None);
    view.edited(due, true);
    view.measure_after = None;
    assert_eq!(view.measurement_delay(due), Some(Duration::from_secs(3)));
    assert_eq!(
        view.measurement_delay(due + Duration::from_secs(4)),
        Some(Duration::ZERO)
    );
    assert!(view.recorder_recheck.is_none());
}

#[test]
fn writer_completion_refreshes_even_after_the_fallback_scan_started() {
    let ctx = egui::Context::default();
    refresh_after_write(&ctx);
    assert!(ctx.data(|data| data.get_temp::<Shared>(modal_id()).is_none()));
    let state = Shared::default();
    ctx.data_mut(|data| data.insert_temp(modal_id(), state.clone()));
    state.lock().busy = true;
    refresh_after_write(&ctx);
    refresh_after_write(&ctx);
    let mut view = state.lock();
    assert!(view.measurement_delay(Instant::now()).is_none());
    view.busy = false;
    assert_eq!(view.measurement_delay(Instant::now()), Some(Duration::ZERO));
}

#[test]
fn opening_after_a_gap_refreshes_once_even_with_multiple_layout_passes() {
    let ctx = egui::Context::default();
    let id = egui::Id::unique("visibility");
    assert!(!returned_to_panel(&ctx, id, 1));
    assert!(!returned_to_panel(&ctx, id, 2));
    assert!(!returned_to_panel(&ctx, id, 2));
    assert!(returned_to_panel(&ctx, id, 7));
    assert!(!returned_to_panel(&ctx, id, 7));
    assert!(!returned_to_panel(&ctx, id, 8));
}

#[path = "storage_dialog_tests.rs"]
mod dialog;

#[test]
#[ignore = "requires a native DX12 adapter and isolated SGT_RUNTIME_STATE_ROOT"]
fn render_history_offscreen() -> anyhow::Result<()> {
    let root = crate::paths::runtime_state_root().expect("isolated state required");
    let directory = root.join("storage-layout");
    std::fs::create_dir_all(&directory)?;
    let tmp = crate::paths::TestTempDir::new("history-panel");
    std::fs::write(
        tmp.join("history.json"),
        serde_json::to_vec(&serde_json::json!([
            {"id": 1, "timestamp": "12:00", "item_type": "Text", "text":"Sample text","media_path":""},
            {"id": 2, "timestamp": "11:00", "item_type": "Text", "text":"Second entry","media_path":""}
        ]))?,
    )?;
    let history = crate::history::HistoryManager::for_preview(&tmp);
    let (device, queue) = crate::gui::test_support::native_device();
    for (language, width, dark) in [
        ("en", 320, false),
        ("ko", 320, true),
        ("vi", 320, false),
        ("en", 450, true),
    ] {
        let ctx = egui::Context::default();
        crate::gui::configure_fonts(&ctx);
        AppTheme::apply_global_style(&ctx, dark);
        let text = LocaleText::get(language);
        let mut frame = egui::FullOutput::default();
        let mut query = "Sample".to_owned();
        for _ in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width as f32, 450.0),
                )),
                ..Default::default()
            };
            frame.append(ctx.run_ui(input, |ui| {
                ui.painter()
                    .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
                crate::gui::settings_ui::render_history_panel(
                    ui, &history, &mut query, &text, 450.0,
                );
            }));
        }
        let labels = painted_labels(&frame);
        let bounds = |label: &str| {
            labels
                .iter()
                .find(|(s, _)| s == label)
                .unwrap_or_else(|| panic!("{label} missing in {labels:?}"))
                .1
        };
        let clear = bounds(text.workspace.clear_all_history_btn);
        assert!(clear.right() <= width as f32 && clear.left() >= 0.0);
        assert!(!clear.intersects(bounds("2")));
        assert!(bounds("Sample").top() > clear.bottom());
        let image = crate::gui::test_support::capture(&device, &queue, &ctx, frame, width, 450)?;
        let path = directory.join(format!("history-{language}-{width}.png"));
        assert!(!path.exists(), "use fresh evidence for each run");
        image.save(path)?;
    }
    Ok(())
}

#[test]
fn displayed_file_sizes_use_decimal_units_without_changing_the_cleanup_threshold() {
    assert_eq!(size(0), "0 B");
    assert_eq!(size(999), "999 B");
    assert_eq!(size(1000), "1 kB");
    assert_eq!(size(1_234_567), "1.2 MB");
    assert_eq!(size(999_999_999), "1 GB");
    assert_eq!(size(4_500_000_000), "4.5 GB");
    assert_eq!(size(u64::MAX), "18.4 EB");
    assert_eq!(storage_usage::HIGH_WATER_BYTES, 64 * 1024 * 1024);
    assert_eq!(size(storage_usage::HIGH_WATER_BYTES), "67.1 MB");
}

#[test]
fn storage_layout_fits_narrow_and_wide_settings_in_both_themes() {
    for language in ["en", "vi", "ko"] {
        let text = LocaleText::get(language);
        for dark in [false, true] {
            for width in [272.0, 397.0, 398.0, 570.0] {
                let ctx = egui::Context::default();
                crate::gui::configure_fonts(&ctx);
                AppTheme::apply_global_style(&ctx, dark);
                let result = frame(&ctx, &mut Config::default(), &text, width, vec![]);
                assert!(!result.changed);
                for label in text.storage().categories {
                    result.position(label);
                }
                result.position(text.storage().clean_recorder);
                result.position(text.storage().open_recorder);
                result.position(text.storage().manage_tools);
                result.position(
                    &text
                        .storage()
                        .cache_estimate
                        .replace("{size}", &size(5_000_000)),
                );
                result.position(text.storage().uploads);
                let labels = text.storage();
                result.position(&labels.browser_cache.replace("{size}", &size(600_000_000)));
                result.position(labels.pending);
                assert!(
                    !result
                        .labels
                        .iter()
                        .any(|(s, _)| s == labels.browser_timing)
                );
                let policy = labels
                    .browser_hint
                    .replace("{limit}", &size(storage_usage::HIGH_WATER_BYTES));
                assert!(policy.contains(&size(storage_usage::HIGH_WATER_BYTES)));
                assert!(!policy.contains('{') && !result.labels.iter().any(|(s, _)| s == &policy));
                assert!(result.position(text.storage().clean_recorder).x > 1.0);
            }
        }
    }
}

fn values(config: &Config) -> [usize; 6] {
    [
        config.max_history_items,
        config.max_creation_items,
        config.translation_gummy.max_transcript_items,
        config.tts_playground.recent_clip_limit,
        config.max_screen_record_recent_uploads,
        config.max_screen_record_projects,
    ]
}

#[test]
fn all_limits_commit_only_the_released_value_without_an_extra_step() {
    let policy: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../parity-fixtures/history-ui/state-machine.json"
    ))
    .unwrap();
    let retention = &policy["retention"];
    assert_eq!(retention["loweringRequiresApply"], false);
    assert_eq!(retention["commitOnRelease"], true);
    assert_eq!(retention["settingsOnly"], true);
    for language in ["en", "vi", "ko"] {
        let ctx = egui::Context::default();
        crate::gui::configure_fonts(&ctx);
        AppTheme::apply_global_style(&ctx, false);
        let mut config = Config::default();
        assert_eq!(values(&config), [50, 50, 50, 10, 12, 50]);
        let locale = LocaleText::get(language);
        let text = locale.storage();
        let render = |config: &mut Config, events| frame(&ctx, config, &locale, 570.0, events);
        let labels = [
            text.library,
            text.creation,
            text.transcript_limit,
            text.clips,
            text.uploads,
            text.projects,
        ];
        for (index, label) in labels.into_iter().enumerate() {
            let initial = render(&mut config, vec![]);
            let before = values(&config);
            let start = egui::pos2(390.0, initial.position(label).y);
            let mut press = click(start);
            press.pop();
            assert!(!render(&mut config, press).changed);
            let end = egui::pos2(398.0, start.y);
            let moving = render(&mut config, vec![egui::Event::PointerMoved(end)]);
            assert!(!moving.changed);
            assert_eq!(values(&config), before);
            let release = click(end).pop().unwrap();
            assert!(render(&mut config, vec![release]).changed, "{label}");
            let mut expected = before;
            expected[index] = values(&config)[index];
            moving.position(&expected[index].to_string());
            assert!(expected[index] < before[index], "{label} {expected:?}");
            assert_eq!(values(&config), expected);
            assert!(!render(&mut config, vec![]).changed);
            assert!(!config.auto_delete_recorded_projects);
        }
        let original = values(&config);
        let off = render(&mut config, vec![]);
        off.position(text.recording_note);
        assert!(!off.labels.iter().any(|(s, _)| s == text.recording_note_on));
        let on = render(&mut config, click(off.position(text.include_recordings)));
        assert!(on.changed);
        on.position(text.recording_note_on);
        assert!(!on.labels.iter().any(|(s, _)| s == text.recording_note));
        assert!(config.auto_delete_recorded_projects);
        assert_eq!(values(&config), original);
    }
}

#[test]
fn a_pointer_release_after_leaving_storage_cannot_commit_an_abandoned_drag() {
    let ctx = egui::Context::default();
    crate::gui::configure_fonts(&ctx);
    let mut config = Config::default();
    let text = LocaleText::get("en");
    let original = values(&config);
    let idle = frame(&ctx, &mut config, &text, 570.0, vec![]);
    let mut drag = click(egui::pos2(390.0, idle.position(text.storage().library).y));
    let release = drag.pop().unwrap();
    assert!(!frame(&ctx, &mut config, &text, 570.0, drag).changed);
    // Another settings window replaced the dialog before the pointer came up.
    crate::gui::test_support::run_ui(
        &ctx,
        egui::RawInput {
            events: vec![release],
            ..Default::default()
        },
        |_| {},
    );
    let reopen = click(egui::pos2(14.0, 18.0));
    assert!(!frame(&ctx, &mut config, &text, 570.0, reopen).changed);
    assert_eq!(values(&config), original);
}

#[test]
fn escaping_a_drag_or_changing_the_underlying_setting_cannot_remove_items() {
    for external in [false, true] {
        let ctx = egui::Context::default();
        crate::gui::configure_fonts(&ctx);
        let mut config = Config::default();
        let text = LocaleText::get("en");
        let render = |config: &mut Config, events| frame(&ctx, config, &text, 570.0, events);
        let first = render(&mut config, vec![]);
        let start = egui::pos2(390.0, first.position(text.storage().library).y);
        let mut press = click(start);
        let release = press.pop().unwrap();
        assert!(!render(&mut config, press).changed);
        if external {
            config.max_history_items = 72;
        } else {
            let esc = egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            assert!(!render(&mut config, vec![esc]).changed);
        }
        assert!(!render(&mut config, vec![release]).changed);
        assert_eq!(config.max_history_items, if external { 72 } else { 50 });
    }
}
