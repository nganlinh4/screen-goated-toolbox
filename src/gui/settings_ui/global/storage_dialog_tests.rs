use super::*;
use crate::gui::settings_ui::global::SettingsHub;

#[path = "storage_cleanup_tests.rs"]
mod cleanup;

struct Preview {
    ctx: egui::Context,
    hub: SettingsHub,
    config: Config,
    text: LocaleText,
    size: egui::Vec2,
    width: f32,
    downloads: Option<crate::gui::settings_ui::download_manager::DownloadManager>,
    model_snapshots: usize,
}

impl Preview {
    fn new(language: &str, dark: bool, size: egui::Vec2) -> Self {
        let ctx = egui::Context::default();
        crate::gui::configure_fonts(&ctx);
        AppTheme::apply_global_style(&ctx, dark);
        Self {
            ctx,
            hub: SettingsHub::default(),
            config: Config::default(),
            text: LocaleText::get(language),
            size,
            width: (size.x - 24.0).min(476.0),
            downloads: None,
            model_snapshots: 0,
        }
    }

    fn seed(&self, usage: Usage) {
        let shared = Arc::new(Mutex::new(View {
            recorder_ready: usage.recordings_folder,
            usage: Some(Arc::new(usage)),
            ..View::default()
        }));
        self.ctx
            .data_mut(|data| data.insert_temp(modal_id(), shared));
    }

    fn render(&mut self, events: Vec<egui::Event>) -> (Frame, egui::FullOutput) {
        let mut changed = false;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            events,
            time: Some(self.ctx.cumulative_frame_nr() as f64 / 10.0),
            ..Default::default()
        };
        let output = self.ctx.run_ui(input, |ui| {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
            egui::Frame::new().inner_margin(12.0).show(ui, |ui| {
                ui.set_width(self.width);
                if let Some(downloads) = self.downloads.as_mut() {
                    changed |= crate::gui::settings_ui::render_global_settings(
                        ui,
                        &mut self.config,
                        &mut false,
                        &mut false,
                        &mut false,
                        &mut false,
                        || {
                            self.model_snapshots += 1;
                            Default::default()
                        },
                        &None,
                        &crate::updater::UpdateStatus::Idle,
                        &mut false,
                        &mut crate::gui::startup::Startup::disabled(),
                        false,
                        &self.text,
                        &mut self.hub,
                        &mut false,
                        downloads,
                    );
                } else {
                    self.hub.shortcuts(ui, &self.text);
                    changed |= self.hub.storage_dialog(ui, &mut self.config, &self.text);
                }
            });
        });
        let labels = painted_labels(&output);
        (Frame { changed, labels }, output)
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Frame {
        let (frame, mut output) = self.render(events);
        output.textures_delta.clear();
        frame
    }

    fn open(&mut self) -> Frame {
        let initial = self.frame(vec![]);
        let point = initial.position(self.text.storage().button);
        self.frame(click(point));
        self.frame(vec![]);
        self.frame(vec![])
    }
}

fn visible(frame: &Frame, name: &str) -> bool {
    frame.labels.iter().any(|(label, _)| label == name)
}

#[test]
fn storage_loads_in_the_background_and_refreshes_on_reopen() {
    fn measured(state: &Shared) -> Arc<Usage> {
        let start = Instant::now();
        loop {
            let view = state.lock().clone();
            assert!(view.failed.is_none());
            if !view.busy {
                return view.usage.expect("completed measurement");
            }
            assert!(start.elapsed() < Duration::from_secs(5), "scan timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    let mut ui = Preview::new("vi", false, egui::vec2(1000.0, 720.0));
    ui.downloads = Some(Default::default());
    let before = values(&ui.config);
    let labels = ui.text.storage();
    ui.frame(vec![]);
    assert!(
        ui.ctx
            .data(|data| data.get_temp::<Shared>(modal_id()).is_none())
    );
    let opened = ui.open();
    opened.position(labels.library);
    let state = ui
        .ctx
        .data(|data| data.get_temp::<Shared>(modal_id()).unwrap());
    let first = measured(&state);
    let ready = ui.frame(vec![]);
    assert!(Arc::ptr_eq(&measured(&state), &first));
    let refresh = ready.position(labels.refresh);
    assert!(!ui.frame(click(refresh)).changed);
    let second = measured(&state);
    assert!(!Arc::ptr_eq(&first, &second));
    refresh_after_write(&ui.ctx);
    refresh_after_write(&ui.ctx);
    assert!(!ui.frame(vec![]).changed);
    let automatic = measured(&state);
    assert!(!Arc::ptr_eq(&second, &automatic));
    ui.frame(vec![]);
    assert!(Arc::ptr_eq(&automatic, &measured(&state)));
    ui.frame(click(egui::pos2(5.0, 5.0)));
    assert!(!visible(&ui.frame(vec![]), labels.title));
    ui.open().position(labels.title);
    assert!(!Arc::ptr_eq(&automatic, &measured(&state)));
    assert_eq!(values(&ui.config), before);
    assert_eq!(ui.model_snapshots, 0);
}

#[test]
fn global_settings_load_model_usage_only_on_the_usage_tab() {
    let mut ui = Preview::new("en", false, egui::vec2(1100.0, 780.0));
    ui.downloads = Some(Default::default());
    ui.seed(Usage::layout_fixture());
    let opened = ui.open();
    opened.position(ui.text.storage().title);
    let before = values(&ui.config);
    let start = egui::pos2(360.0, opened.position(ui.text.storage().library).y);
    let mut press = click(start);
    press.pop();
    assert!(!ui.frame(press).changed);
    let end = start + egui::vec2(12.0, 0.0);
    assert!(!ui.frame(vec![egui::Event::PointerMoved(end)]).changed);
    assert_eq!(values(&ui.config), before);
    assert!(ui.frame(vec![click(end).pop().unwrap()]).changed);
    let updated = values(&ui.config);
    assert!(updated[0] < before[0]);
    assert_eq!(updated[1..], before[1..]);
    assert!(!ui.frame(click(egui::pos2(5.0, 5.0))).changed);
    let closed = ui.frame(vec![]);
    assert!(!visible(&closed, ui.text.storage().title));
    assert_eq!(values(&ui.config), updated);
    ui.frame(click(
        closed.position(ui.text.model_catalog.models_hub_button),
    ));
    ui.frame(vec![]);
    let priority = ui.frame(vec![]);
    assert_eq!(ui.model_snapshots, 0);
    ui.frame(click(
        priority.position(ui.text.model_catalog.models_hub_tab_usage),
    ));
    assert!(ui.model_snapshots > 0);
    ui.frame(vec![]);
    let before_idle = ui.model_snapshots;
    let usage = ui.frame(vec![]);
    assert_eq!(ui.model_snapshots, before_idle + 1);
    ui.frame(click(
        usage.position(ui.text.model_catalog.models_hub_tab_priority),
    ));
    ui.frame(vec![]);
    assert_eq!(ui.model_snapshots, before_idle + 1);
}

#[test]
fn storage_is_a_localized_shortcut_and_only_opens_on_request() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../parity-fixtures/mobile-shell/ui-language-theme.json"
    ))
    .unwrap();
    let policy = &fixture["storageOverview"];
    assert_eq!(policy["entryPoint"], "settingsAction");
    assert_eq!(policy["presentation"], "dialog");
    assert_eq!(policy["inlinePanel"], false);
    assert_eq!(policy["openByDefault"], false);
    assert_eq!(policy["dismissPreservesSettings"], true);
    assert_eq!(policy["manageToolsReplacesStorage"], true);
    for field in [
        "liveCountWhileDragging",
        "discardCancelledDrag",
        "measureAfterCleanup",
    ] {
        assert_eq!(policy[field], true);
    }
    assert_eq!(policy["revealControlsOnOpen"], true);
    for language in ["en", "vi", "ko"] {
        for dark in [false, true] {
            let mut ui = Preview::new(language, dark, egui::vec2(1000.0, 720.0));
            let before = values(&ui.config);
            let initial = ui.frame(vec![]);
            let text = &ui.text;
            let labels = text.storage();
            assert_eq!(policy["buttonLabels"][language], labels.button);
            assert_eq!(policy["dialogTitles"][language], labels.title);
            assert_eq!(policy["manageToolsLabels"][language], labels.manage_tools);
            assert_eq!(policy["limitHeadings"][language], labels.limits);
            assert_eq!(policy["limitNotices"][language], labels.limit_note);
            assert_eq!(policy["creationLabels"][language], labels.creation);
            assert_eq!(
                policy["transcriptLabels"][language],
                labels.transcript_limit
            );
            assert_eq!(labels.library, text.workspace.history_title);
            assert!(
                labels
                    .transcript_hint
                    .contains(text.translation_gummy.translation_gummy_title)
            );
            assert!(
                labels
                    .clips_hint
                    .contains(text.tts_playground.tts_playground_title)
            );
            assert!(!visible(&initial, labels.title));
            assert!(!visible(&initial, labels.library));
            assert!(
                ui.ctx
                    .data(|data| data.get_temp::<Shared>(modal_id()).is_none())
            );
            let row = [
                text.model_catalog.models_hub_button,
                text.auxiliary.managed_tools.downloaded_tools_button,
                text.tts_playground.tts_settings_button,
                labels.button,
                text.shell.help_assistant_btn,
            ]
            .map(|name| initial.position(name));
            for pair in row.windows(2) {
                assert!(
                    pair[0].x < pair[1].x && (pair[0].y - pair[1].y).abs() < 1.0,
                    "{language} settings actions do not fit in one row: {row:?}"
                );
            }
            ui.seed(Usage::layout_fixture());
            let opened = ui.open();
            assert!(!opened.changed);
            let labels = ui.text.storage();
            opened.position(labels.title);
            opened.position(labels.projects);
            assert!(opened.position(labels.refresh).x > opened.position(labels.library).x);
            let esc = egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            assert!(!ui.frame(vec![esc]).changed);
            let closed = ui.frame(vec![]);
            assert!(!visible(&closed, ui.text.storage().title));
            assert!(!visible(&closed, ui.text.storage().library));
            assert_eq!(values(&ui.config), before);
        }
    }
}

#[test]
fn storage_action_and_dialog_stay_in_bounds_across_viewport_changes() {
    for language in ["en", "vi", "ko"] {
        for width in [320.0, 390.0, 580.0, 900.0, 904.0, 1000.0, 1536.0] {
            let mut ui = Preview::new(language, true, egui::vec2(width, 720.0));
            ui.seed(Usage::layout_fixture());
            let initial = ui.frame(vec![]);
            let opened = ui.open();
            let labels = ui.text.storage();
            opened.position(labels.title);
            opened.position(labels.library);
            for (name, rect) in initial.labels.iter().chain(opened.labels.iter()) {
                assert!(
                    rect.left() >= 0.0 && rect.right() <= width,
                    "{language} at {width}, {name} overflows: {rect:?}"
                );
            }
            assert!(!opened.changed);
        }
    }
}

#[test]
fn an_empty_scan_has_no_cleanup_action_and_backdrop_dismisses_it() {
    let mut ui = Preview::new("en", false, egui::vec2(1000.0, 720.0));
    ui.seed(Usage::default());
    let opened = ui.open();
    opened.position(ui.text.storage().empty_cache);
    assert!(!visible(&opened, ui.text.storage().clean));
    assert!(!visible(&opened, ui.text.storage().clean_recorder));
    assert!(!visible(&opened, ui.text.storage().clean_browser));
    assert!(!ui.frame(click(egui::pos2(5.0, 5.0))).changed);
    assert!(!visible(&ui.frame(vec![]), ui.text.storage().title));
}

#[test]
fn failed_storage_actions_name_the_operation_and_keep_the_retry_available() {
    for language in ["en", "vi", "ko"] {
        let mut ui = Preview::new(language, false, egui::vec2(1000.0, 720.0));
        let text = ui.text.storage();
        let usage = Arc::new(Usage::layout_fixture());
        let state = Arc::new(Mutex::new(View {
            failed: Some(Action::Measure),
            ..View::default()
        }));
        ui.ctx
            .data_mut(|data| data.insert_temp(modal_id(), state.clone()));
        let opened = ui.open();
        opened.position(text.measure_failed);
        opened.position(text.refresh);
        assert!(!visible(&opened, text.checking));

        {
            let mut view = state.lock();
            view.usage = Some(usage.clone());
            view.failed = Some(Action::Recordings);
        }
        let folder = ui.frame(vec![]);
        folder.position(text.recordings_failed);
        folder.position(text.recordings);
        assert!(!visible(&folder, text.measure_failed));

        state.lock().failed = Some(Action::Clean(usage));
        let clean = ui.frame(vec![]);
        clean.position(text.cleanup_failed);
        clean.position(text.clean_recorder);
        assert!(!visible(&clean, text.measure_failed));
        assert!(!visible(&clean, text.recordings_failed));
    }
}

#[test]
fn cache_action_names_only_what_can_still_be_cleared() {
    for language in ["en", "vi", "ko"] {
        for recorder in [false, true] {
            for browser in [None, Some("common"), Some("other")] {
                let mut usage = Usage::layout_fixture();
                if let Some(name) = browser {
                    usage = usage.with_browser_candidate(name);
                }
                if !recorder {
                    usage.recorder_candidates = 0;
                }
                let mut ui = Preview::new(language, false, egui::vec2(1000.0, 720.0));
                ui.seed(usage);
                let opened = ui.open();
                let labels = ui.text.storage();
                let available = browser.is_some();
                assert_eq!(visible(&opened, labels.clean), recorder && available);
                assert_eq!(
                    visible(&opened, labels.clean_browser),
                    !recorder && available
                );
                assert_eq!(
                    visible(&opened, labels.clean_recorder),
                    recorder && !available
                );
                assert_eq!(visible(&opened, labels.pending), !available);
                assert_eq!(
                    visible(&opened, labels.browser_timing),
                    browser == Some("common")
                );
                assert_eq!(
                    visible(&opened, labels.partial_pending),
                    browser == Some("other")
                );
            }
        }
    }
}

#[test]
fn manage_tools_leaves_the_storage_dialog() {
    let mut ui = Preview::new("vi", true, egui::vec2(1000.0, 720.0));
    ui.seed(Usage::layout_fixture());
    let opened = ui.open();
    let manage = opened.position(ui.text.storage().manage_tools);
    assert!(!ui.frame(click(manage)).changed);
    let next = ui.frame(vec![]);
    assert!(!visible(&next, ui.text.storage().title));
}

#[test]
#[ignore = "requires a native DX12 adapter and isolated SGT_RUNTIME_STATE_ROOT"]
fn render_tools_after_storage_offscreen() -> anyhow::Result<()> {
    fn scroll_to_end(width: u32) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(egui::pos2(width as f32 * 0.5, 360.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -2400.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    let root = crate::paths::runtime_state_root().expect("isolated state required");
    let directory = root.join("tools-layout");
    std::fs::create_dir_all(&directory)?;
    let (device, queue) = crate::gui::test_support::native_device();
    let mut overflow = Vec::new();
    for language in ["vi", "en", "ko"] {
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            for width in [390, 720, 1000, 1280] {
                let height = 720;
                let mut ui = Preview::new(language, dark, egui::vec2(width as f32, height as f32));
                ui.downloads = Some(Default::default());
                ui.seed(Usage::layout_fixture());
                let before = values(&ui.config);
                let (initial, mut output) = ui.render(vec![]);
                let mut events = click(initial.position(ui.text.storage().button));
                let mut last = None;
                let choose_tools = if width < 1000 { 28 } else { 4 };
                for i in 0..choose_tools + 8 {
                    let (frame, pass) = ui.render(std::mem::take(&mut events));
                    output.append(pass);
                    if i == 4 {
                        frame.position(ui.text.storage().library);
                        if width < 1000 {
                            events = scroll_to_end(width);
                        }
                    }
                    if i == choose_tools {
                        events = click(frame.position(ui.text.storage().manage_tools));
                    } else if i == 0 || i == choose_tools + 1 {
                        events.push(egui::Event::PointerGone);
                    }
                    last = Some(frame);
                }
                let top = (last.take().unwrap(), output.clone());
                events = scroll_to_end(width);
                for _ in 0..24 {
                    let (frame, pass) = ui.render(std::mem::take(&mut events));
                    output.append(pass);
                    last = Some(frame);
                }
                assert_eq!(before, values(&ui.config));
                let text = &ui.text.auxiliary.managed_tools;
                let bottom = (last.unwrap(), output);
                bottom.0.position(text.tool_visual_grounder);
                bottom.0.position(text.tool_desc_visual_grounder);
                for (name, (frame, output)) in [("tools", top), ("tools-more", bottom)] {
                    assert!(!visible(&frame, ui.text.storage().title));
                    let image = crate::gui::test_support::capture(
                        &device, &queue, &ui.ctx, output, width, height,
                    )?;
                    let path = directory.join(format!("{name}-{language}-{mode}-{width}.png"));
                    assert!(!path.exists(), "use fresh evidence for each run");
                    image.save(path)?;
                    frame.position(text.downloaded_tools_title);
                    frame.position(text.downloaded_tools_clean_all);
                    for (label, rect) in frame
                        .labels
                        .iter()
                        .skip_while(|(s, _)| s != text.downloaded_tools_title)
                    {
                        if rect.left() < -0.5 || rect.right() > width as f32 + 0.5 {
                            overflow
                                .push(format!("{language} at {width}, {label} overflows {rect:?}"));
                        }
                    }
                }
            }
        }
    }
    assert!(overflow.is_empty(), "{}", overflow.join("\n"));
    Ok(())
}

#[test]
#[ignore = "requires a native DX12 adapter and isolated SGT_RUNTIME_STATE_ROOT"]
fn render_storage_settings_offscreen() -> anyhow::Result<()> {
    let root = crate::paths::runtime_state_root().expect("isolated state required");
    let directory = root.join("storage-layout");
    std::fs::create_dir_all(&directory)?;
    let (device, queue) = crate::gui::test_support::native_device();
    for language in ["en", "vi", "ko"] {
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            for (width, height) in [(500, 720), (1000, 720), (390, 620)] {
                let mut ui = Preview::new(language, dark, egui::vec2(width as f32, height as f32));
                if width >= 500 {
                    ui.downloads = Some(Default::default());
                }
                let mut usage = if dark {
                    Usage::layout_fixture()
                } else {
                    Usage::layout_fixture().with_browser_candidate("common")
                };
                usage.incomplete = width == 390;
                ui.seed(usage);
                let (initial, mut output) = ui.render(vec![]);
                let mut events = if width == 500 {
                    vec![]
                } else {
                    click(initial.position(ui.text.storage().button))
                };
                let mut final_frame = None;
                for i in 0..5 {
                    let (frame, pass) = ui.render(std::mem::take(&mut events));
                    output.append(pass);
                    if i == 0 {
                        events.push(egui::Event::PointerGone);
                    }
                    final_frame = Some(frame);
                }
                let image = crate::gui::test_support::capture(
                    &device, &queue, &ui.ctx, output, width, height,
                )?;
                let path = directory.join(format!("storage-{language}-{mode}-{width}.png"));
                assert!(!path.exists(), "use fresh evidence for each run");
                image.save(path)?;
                let frame = final_frame.unwrap();
                if width == 500 {
                    frame.position(ui.text.storage().button);
                    assert!(!visible(&frame, ui.text.storage().title));
                    assert!(!visible(&frame, ui.text.storage().library));
                } else {
                    frame.position(ui.text.storage().library);
                    if width == 1000 {
                        frame.position(ui.text.storage().manage_tools);
                        let labels = ui.text.storage();
                        frame.position(if dark {
                            labels.clean_recorder
                        } else {
                            labels.clean
                        });
                    }
                }
            }
        }
    }
    Ok(())
}
