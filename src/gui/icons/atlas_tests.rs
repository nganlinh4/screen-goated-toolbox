use super::{ALL_ICONS, Icon, icon_texture, native_mask};
use eframe::egui::{self, ColorImage, Context, TextureId};
use std::collections::HashMap;

const COMMON: &[u32] = &[11, 12, 13, 15, 17];

fn draw(ctx: &Context, sizes: &[u32], icons: &[Icon]) -> (usize, usize) {
    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        for &pixels in sizes {
            for &icon in icons {
                std::hint::black_box(icon_texture(ui.ctx(), icon, pixels));
            }
        }
    });
    let manager = ctx.tex_manager();
    let textures = manager.read();
    let mut uploads = 0;
    let mut bytes = 0;
    for (id, meta) in textures.allocated() {
        if meta.name.starts_with("icon-atlas") {
            bytes += meta.bytes_used();
            uploads += frame
                .textures_delta
                .set
                .get(id)
                .map_or(0, |items| items.len());
        }
    }
    frame.textures_delta.clear();
    (uploads, bytes)
}

#[test]
fn small_controls_share_one_upload_and_reuse_it_per_context() {
    for _ in 0..2 {
        let ctx = Context::default();
        let icons = &ALL_ICONS[..5];
        let (uploads, bytes) = draw(&ctx, COMMON, icons);
        assert_eq!(uploads, 1);
        assert!(bytes > 0 && bytes <= 128 * 128 * 4);
        assert_eq!(draw(&ctx, COMMON, icons), (0, bytes));
    }
}

#[test]
fn extreme_targets_keep_exact_clamped_sizes_and_aliases() {
    let ctx = Context::default();
    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        let tiny = icon_texture(ui.ctx(), Icon::Copy, 0);
        assert_eq!(tiny, icon_texture(ui.ctx(), Icon::CopySmall, 6));
        let large = icon_texture(ui.ctx(), Icon::Copy, u32::MAX);
        assert_eq!(large, icon_texture(ui.ctx(), Icon::CopyDisabled, 512));
        assert_ne!(tiny.0, large.0);
    });
    let manager = ctx.tex_manager();
    let textures = manager.read();
    let mut sides: Vec<_> = textures
        .allocated()
        .filter(|(_, meta)| meta.name == "icon-atlas")
        .map(|(_, meta)| meta.resolution[0])
        .collect();
    sides.sort_unstable();
    assert_eq!(sides, [128, 516]);
    frame.textures_delta.clear();
}

#[test]
fn zoom_changes_retire_unused_pages_and_keep_active_icons() {
    let ctx = Context::default();
    let mut peak = 0;
    for pixels in 6..=84 {
        peak = peak.max(draw(&ctx, &[pixels], &[Icon::Settings]).1);
    }
    for _ in 0..24 {
        draw(&ctx, &[16], &[Icon::Settings]);
    }
    let (uploads, settled) = draw(&ctx, &[16], &[Icon::Settings]);
    assert_eq!(uploads, 0);
    assert!(
        settled > 0 && settled < peak,
        "settled {settled}, peak {peak}"
    );
    assert!(peak < 1024 * 1024, "retained {peak} bytes");
    for _ in 0..24 {
        draw(&ctx, &[], &[]);
    }
    assert_eq!(draw(&ctx, &[], &[]), (0, 0));
}

fn apply_updates(pages: &mut HashMap<TextureId, ColorImage>, frame: &mut egui::FullOutput) {
    for (id, updates) in frame.textures_delta.set.drain() {
        if id == TextureId::default() {
            continue;
        }
        for delta in updates {
            let egui::ImageData::Color(image) = delta.image;
            if let Some([x, y]) = delta.pos {
                let page = pages.get_mut(&id).unwrap();
                for row in 0..image.height() {
                    for col in 0..image.width() {
                        page[(x + col, y + row)] = image[(col, row)];
                    }
                }
            } else {
                pages.insert(id, std::sync::Arc::unwrap_or_clone(image));
            }
        }
    }
    for id in frame.textures_delta.free.drain() {
        pages.remove(&id);
    }
}

#[test]
fn every_placed_icon_and_gutter_matches_the_native_mask_after_updates() {
    let ctx = Context::default();
    let mut pages = HashMap::new();
    for size in [11, 24, 33, 67] {
        for batch in ALL_ICONS.chunks(13) {
            let mut drawn = Vec::new();
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                drawn.clear();
                for &icon in batch {
                    drawn.push((icon, icon_texture(ui.ctx(), icon, size)));
                }
            });
            apply_updates(&mut pages, &mut frame);
            for (icon, (id, uv)) in drawn {
                let image = &pages[&id];
                let x = (uv.min.x * image.width() as f32).round() as usize;
                let y = (uv.min.y * image.height() as f32).round() as usize;
                let (n, mask) = native_mask(icon, size);
                assert_eq!((uv.max.x * image.width() as f32).round() as usize, x + n);
                assert_eq!((uv.max.y * image.height() as f32).round() as usize, y + n);
                for row in y - 2..y + n + 2 {
                    for col in x - 2..x + n + 2 {
                        let value = if (y..y + n).contains(&row) && (x..x + n).contains(&col) {
                            mask[(row - y) * n + col - x]
                        } else {
                            0
                        };
                        assert_eq!(image[(col, row)].to_array(), [value; 4], "{icon:?}/{size}");
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "local timing of context-local texture creation and reuse"]
fn measure_icon_pages() {
    use std::time::Instant;

    let ctx = Context::default();
    draw(&ctx, &[], &[]);
    let icons = &ALL_ICONS[..5];
    let start = Instant::now();
    let (uploads, bytes) = draw(&ctx, COMMON, icons);
    let cold = start.elapsed().as_nanos();
    let start = Instant::now();
    for _ in 0..64 {
        assert_eq!(draw(&ctx, COMMON, icons), (0, bytes));
    }
    let warm = (start.elapsed() / 64).as_nanos();
    let start = Instant::now();
    draw(&ctx, COMMON, ALL_ICONS);
    let fill = start.elapsed().as_nanos();
    let start = Instant::now();
    for _ in 0..32 {
        assert_eq!(draw(&ctx, COMMON, ALL_ICONS).0, 0);
    }
    let dense = (start.elapsed() / 32).as_nanos();
    println!("icon_pages {cold} {warm} {fill} {dense} {uploads} {bytes}");
}
