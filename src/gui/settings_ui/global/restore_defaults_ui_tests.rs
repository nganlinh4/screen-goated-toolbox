use super::*;

#[test]
fn modal_fits_the_minimum_window_in_every_supported_locale() {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1245.0, 660.0));

    for language in ["en", "vi", "ko"] {
        let context = egui::Context::default();
        crate::gui::configure_fonts(&context);
        crate::gui::theme::AppTheme::apply_global_style(&context, false);
        let mut config = Config::default();
        let text = LocaleText::get(language);
        let mut show_modal = true;
        let mut run_at_startup = false;
        let mut startup = Startup::disabled();
        let mut observed_rects = Vec::new();

        // Anchored egui Areas learn their content size in the first frame and
        // use it for exact centering from the second frame onward.
        for frame in 0..2 {
            let _ = crate::gui::test_support::run_ui(
                &context,
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(frame as f64 / 60.0),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        assert!(!render_restore_defaults_modal(
                            ui,
                            &mut config,
                            &text,
                            &mut show_modal,
                            &mut run_at_startup,
                            &mut startup,
                        ));
                    });
                },
            );
            observed_rects.push(
                context
                    .data(|data| {
                        data.get_temp::<egui::Rect>(egui::Id::unique(
                            "restore_defaults_modal_test_rect",
                        ))
                    })
                    .expect("modal rect should be captured"),
            );
        }

        let modal_rect = *observed_rects.last().unwrap();
        assert!(
            screen.contains_rect(modal_rect),
            "{language} modal overflowed minimum viewport: {observed_rects:?}"
        );
        assert!(
            modal_rect.height() <= screen.height() - 40.0,
            "{language} modal left too little vertical breathing room: {observed_rects:?}"
        );
    }
}

#[test]
fn restore_copy_uses_the_supported_locale_feature_names() {
    let vi = LocaleText::get("vi");
    assert_eq!(
        vi.global_settings.restore_defaults_models_description,
        "Khôi phục thứ tự ưu tiên và các tuỳ chỉnh mô hình."
    );
    assert!(
        vi.global_settings
            .restore_defaults_audio_description
            .contains("Sân chơi TTS")
    );
    assert!(
        vi.global_settings
            .restore_defaults_shortcuts_description
            .contains("Quay MH")
    );
    assert!(
        vi.global_settings
            .restore_defaults_shortcuts_description
            .contains("Bánh mỳ chuyển ngữ")
    );
    assert_eq!(
        vi.global_settings.restore_defaults_kept_note,
        "Luôn giữ lại: ngôn ngữ, mã API, nhà cung cấp đang bật, URL Ollama, mô hình tùy chỉnh và công cụ/mô hình đã tải, các preset yêu thích và toàn bộ phím tắt."
    );
    let ko = LocaleText::get("ko");
    assert!(
        ko.global_settings
            .restore_defaults_audio_description
            .contains("TTS 플레이그라운드")
    );
    assert!(
        ko.global_settings
            .restore_defaults_shortcuts_description
            .contains("통역 곤약")
    );
}
