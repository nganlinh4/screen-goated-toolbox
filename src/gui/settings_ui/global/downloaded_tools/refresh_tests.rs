use super::{
    backgrounds::{pack_status, render_background_downloads_section},
    pointer_packs::render_pointer_pack_downloads_section,
};
use crate::gui::{locale::LocaleText, theme::AppTheme};
use eframe::egui;

#[test]
#[ignore = "requires an isolated SGT_RUNTIME_STATE_ROOT and real status scans"]
fn pack_status_refresh_preserves_card_heights() {
    crate::paths::runtime_state_root().expect("isolated status checks");
    for lang in ["en", "vi", "ko"] {
        let ctx = egui::Context::default();
        crate::gui::configure_fonts(&ctx);
        AppTheme::apply_global_style(&ctx, false);
        let text = LocaleText::get(lang);
        for width in [288.0, 510.0, 618.0] {
            let frame = || {
                let mut heights = [0.0; 2];
                let output =
                    crate::gui::test_support::run_ui(&ctx, egui::RawInput::default(), |ui| {
                        ui.set_width(width);
                        for (i, render) in [
                            render_background_downloads_section,
                            render_pointer_pack_downloads_section,
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            heights[i] = ui.scope(|ui| render(ui, &text)).response.rect.height();
                        }
                    });
                let checking = crate::gui::test_support::painted_labels(&output)
                    .iter()
                    .any(|(s, _)| s == text.auxiliary.download.download_status_checking);
                (heights, checking)
            };
            pack_status::invalidate_backgrounds();
            pack_status::invalidate_pointers();
            let (first, checking) = frame();
            assert!(checking);
            let start = std::time::Instant::now();
            let settled = loop {
                let (current, checking) = frame();
                if !checking {
                    break current;
                }
                assert!(start.elapsed().as_secs() < 5, "status never settled");
                std::thread::yield_now();
            };
            println!("pack_layout {lang} {width} {first:?} {settled:?}");
            assert_eq!(first, settled);
        }
    }
}

#[test]
fn refresh_bursts_reuse_the_shared_io_workers() {
    use super::status_cache::StatusCache;
    use std::time::Duration;
    let cache = StatusCache::new();
    let mut threads = std::collections::HashSet::new();
    for value in 0..24 {
        let (tx, rx) = std::sync::mpsc::channel();
        cache.get(
            Duration::ZERO,
            move || value,
            move || {
                let _ = tx.send(std::thread::current().id());
            },
        );
        threads.insert(rx.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    println!("status_refresh_threads {}", threads.len());
    assert!(threads.len() < 24, "each status check started a new thread");
}
