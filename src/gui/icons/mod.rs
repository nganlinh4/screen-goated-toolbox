// --- ICON RENDERER ---
// Renders curated Material Symbols Rounded glyphs from deterministic build-time
// quantized vector bytecode (`icon-vectors.bin`). Runtime code inflates the
// ~9 KB vector pack once, rasterizes requested physical pixel sizes on demand
// with a compact analytical scanline rasterizer, caches GPU textures per size,
// and tints the white masks; the signed host contains no SVG parser.

mod raster;

use eframe::egui;
use std::sync::{Arc, LazyLock};

/// Standard icon sizes (logical px). Reference these instead of magic numbers so
/// the icon scale stays consistent and is tunable in ONE place.
/// - `ICON_XS` micro badge (e.g. search-capability marker)
/// - `ICON_SM` compact rows / icons next to ~13px text
/// - `ICON_MD` default inline icon (headers, provider badges, node types)
/// - `ICON_LG` emphasis: row-action buttons, preset-type icon, modal-title icon
/// - `ICON_XL` standalone toolbar/control button (`icon_button` default)
///
/// Dropdown chevrons instead track `ui.spacing().icon_width` (egui's combo-arrow
/// size) so they always match egui's own widgets.
pub const ICON_XS: f32 = 13.0;
pub const ICON_SM: f32 = 14.0;
pub const ICON_MD: f32 = 16.0;
pub const ICON_LG: f32 = 18.0;
pub const ICON_XL: f32 = 20.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Icon {
    Settings,

    EyeOpen,
    EyeClosed,
    Microphone,
    Image,

    Text,        // 'T' icon for text presets
    Delete,      // Trash can (presets)
    DeleteLarge, // Larger trash can (history items)

    Folder,        // Open media folder
    Copy,          // Copy text
    CopySmall,     // Smaller copy icon for preset buttons
    Close,         // "X" for clearing search / closing
    Plus,          // Add/create action
    Edit,          // Rename/edit action
    DragIndicator, // Six-dot preset reorder handle

    TextSelect,      // Text-selection preset (italic glyph)
    Keyboard,        // Typing preset (keyboard glyph)
    Speaker,         // Device audio source
    SpeakerDisabled, // Speaker with cross (disabled TTS)
    CopyDisabled,    // Copy icon with cross (disabled auto-copy)
    Lightbulb,       // Tips
    Realtime,        // Streaming waves (realtime audio)
    Rtt,             // Live Translate / real-time text
    Star,            // Outline star (non-favorite)
    StarFilled,      // Filled star (favorite)
    Sun,             // Light mode
    Moon,            // Dark mode
    Device,          // Monitor/Device (system theme)
    History,         // History (clock)
    Priority,        // Model priority chain
    Pointer,         // Mouse pointer/cursor

    // Title-bar / launch / settings (icon choices aligned with the Android app)
    Album,            // Be a DJ / PromptDJ  (Android: ms_album)
    Movie,            // Download manager — video downloader  (Android: ms_movie)
    Videocam,         // Screen record
    AutoStories,      // Help assistant  (Android: ms_auto_stories)
    BarChart,         // Usage statistics  (Android: ms_bar_chart)
    Download,         // Downloaded tools  (Android: ms_download)
    SettingsVoice,    // TTS / voice settings  (Android: ms_settings_voice)
    CleaningServices, // Storage & cleanup (Android: ms_cleaning_services)
    BreakfastDining,  // Translation gummy ("bánh mỳ")  (Android: ms_breakfast_dining)
    DeployedCode,     // Image to 3D  (Android: ms_deployed_code)
    DrawCollage,      // Image to SVG (Android: ms_draw_collage)

    // Providers (aligned with the Android settings dialog)
    ElectricBolt, // groq        (Android: ms_electric_bolt)
    AutoAwesome,  // google / gemini  (Android: ms_auto_awesome)
    Translate,    // google-gtx  (Android: ms_translate)
    Terminal,     // ollama      (Android: ms_terminal)
    Public,       // openrouter  (Android: ms_public)
    QrCode,       // qrserver
    Rocket,       // taalas
    Search,
    Stat3,
    Stat2,
    Stat1,
    StatMinus1,
    StatMinus2,
    StatMinus3,

    // Reorder + dropdown/collapsing chevrons (keyboard-arrow family)
    ArrowUp,
    ArrowDown,
    ArrowRight,
    // Straight "flow" arrow (A → B), distinct from the chevron family above.
    ArrowRightAlt,
    // Notched flow arrow used inline inside "X → Y" labels (node titles etc.).
    LineEndArrowNotch,
    // Computer Control preset (robot/agent).
    SmartToy,

    // Section headers / status
    Key,
    Upgrade,
    Check,
    CheckCircle,
    Warning,
    PottedPlant, // Donation section (Material Symbols potted_plant)
    Logout,

    // Window Controls
    Minimize,
    Maximize,
    Restore,
}

include!(concat!(env!("OUT_DIR"), "/icon_atlas_generated.rs"));

static ICON_VECTORS: LazyLock<Vec<Vec<u8>>> =
    LazyLock::new(|| raster::decode_vector_pack(ICON_VECTORS_DEFLATED, ICON_SPRITE_COUNT));

fn atlas_dimensions(pixels: u32) -> (u32, u32) {
    let cell = pixels + ICON_ATLAS_GUTTER * 2;
    let rows = (ICON_SPRITE_COUNT as u32).div_ceil(ICON_ATLAS_COLUMNS);
    (ICON_ATLAS_COLUMNS * cell, rows * cell)
}

fn build_atlas(pixels: u32) -> egui::ColorImage {
    let (width, height) = atlas_dimensions(pixels);
    let cell = pixels + ICON_ATLAS_GUTTER * 2;
    let mut rgba = vec![0_u8; (width * height * 4) as usize];
    for (index, cmds) in ICON_VECTORS.iter().enumerate() {
        let alpha = raster::rasterize_alpha(cmds, pixels);
        let x = (index as u32 % ICON_ATLAS_COLUMNS) * cell + ICON_ATLAS_GUTTER;
        let y = (index as u32 / ICON_ATLAS_COLUMNS) * cell + ICON_ATLAS_GUTTER;
        for row in 0..pixels {
            let src_row = (row * pixels) as usize;
            let dst_row = ((y + row) * width + x) as usize;
            for col in 0..pixels as usize {
                let value = alpha[src_row + col];
                let dst = (dst_row + col) * 4;
                rgba[dst] = value;
                rgba[dst + 1] = value;
                rgba[dst + 2] = value;
                rgba[dst + 3] = value;
            }
        }
    }
    egui::ColorImage::from_rgba_premultiplied([width as usize, height as usize], &rgba)
}

/// Rasterize one Material Symbol mask directly for native pixel-buffer overlays.
pub(crate) fn native_mask(icon: Icon, target: u32) -> (usize, Vec<u8>) {
    let side = target.clamp(6, 512);
    let mask = raster::rasterize_alpha(&ICON_VECTORS[icon.sprite_index()], side);
    (side as usize, mask)
}

fn icon_texture(ctx: &egui::Context, icon: Icon, target: u32) -> (egui::TextureId, egui::Rect) {
    let pixels = target.clamp(6, 512);
    let (width, height) = atlas_dimensions(pixels);
    // A texture ID is local to its egui context. A thread can render several
    // windows or recreate a context, each with a different texture manager.
    let key = egui::Id::new(("material-icon-atlas", pixels));
    let texture = ctx
        .data(|data| data.get_temp::<Arc<egui::TextureHandle>>(key))
        .map(|handle| handle.id())
        .unwrap_or_else(|| {
            let handle = Arc::new(ctx.load_texture(
                format!("icon-atlas::{pixels}"),
                build_atlas(pixels),
                egui::TextureOptions::LINEAR,
            ));
            ctx.data_mut(|data| data.get_temp_mut_or_insert_with(key, || handle).id())
        });
    let cell = pixels + ICON_ATLAS_GUTTER * 2;
    let index = icon.sprite_index() as u32;
    assert!((index as usize) < ICON_SPRITE_COUNT);
    let x = (index % ICON_ATLAS_COLUMNS) * cell + ICON_ATLAS_GUTTER;
    let y = (index / ICON_ATLAS_COLUMNS) * cell + ICON_ATLAS_GUTTER;
    let uv = egui::Rect::from_min_max(
        egui::pos2(x as f32 / width as f32, y as f32 / height as f32),
        egui::pos2(
            (x + pixels) as f32 / width as f32,
            (y + pixels) as f32 / height as f32,
        ),
    );
    (texture, uv)
}

fn resolved_color(icon: Icon, dark_mode: bool, requested: egui::Color32) -> egui::Color32 {
    if icon == Icon::StarFilled {
        egui::Color32::from_rgb(255, 193, 7)
    } else if icon == Icon::Star && !dark_mode {
        egui::Color32::from_rgb(110, 110, 110)
    } else {
        requested
    }
}

/// Paint `icon`, recolored to `color`, centered in `rect`.
fn render_icon_with_opacity(
    painter: &egui::Painter,
    rect: egui::Rect,
    icon: Icon,
    color: egui::Color32,
    opacity: f32,
) {
    let ctx = painter.ctx();
    // A filled favorite star is conventionally gold, regardless of widget state.
    // The outline (non-favorite) star is a thin frame that washes out on a light
    // background, so give it a darker, more visible shade in light mode.
    let color = resolved_color(icon, ctx.global_style().visuals.dark_mode, color)
        .gamma_multiply(opacity.clamp(0.0, 1.0));
    let ppp = ctx.pixels_per_point().max(0.01);
    // Material Symbols' "filled" glyphs fill their box more heavily than the old
    // thin line-art, so draw them inside ~84% of the allocated rect to keep the
    // visual weight in line with the previous icons (and existing call sizes).
    const GLYPH_FILL: f32 = 0.84;
    let target = rect.width().min(rect.height()) * GLYPH_FILL;
    if target <= 0.5 {
        return;
    }
    // Select the closest build-time raster, draw at a whole number of physical
    // pixels, and snap the destination to the physical grid. Every standard
    // 100-400% Windows scaling target has an exact pre-rasterized page.
    let px = (target * ppp).round().clamp(6.0, 512.0);
    let side = px / ppp;
    let (texture, uv) = icon_texture(ctx, icon, px as u32);
    let mut min = rect.center() - egui::vec2(side, side) * 0.5;
    min.x = (min.x * ppp).round() / ppp;
    min.y = (min.y * ppp).round() / ppp;
    let icon_rect = egui::Rect::from_min_size(min, egui::vec2(side, side));
    // Tint the white glyph -> `color` (white * color = color, alpha preserved).
    painter.image(texture, icon_rect, uv, color);
    // No dedicated "copy-off" Material symbol exists — overlay a slash.
    if icon == Icon::CopyDisabled {
        let r = icon_rect.shrink(side * 0.1);
        painter.line_segment(
            [r.left_bottom(), r.right_top()],
            egui::Stroke::new((side * 0.09).max(1.5), color),
        );
    }
}

fn render_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: egui::Color32) {
    render_icon_with_opacity(painter, rect, icon, color, 1.0);
}

/// Main entry point: Draw a clickable icon button (default `ICON_XL` — the
/// standard for standalone toolbar/control buttons).
pub fn icon_button(ui: &mut egui::Ui, icon: Icon) -> egui::Response {
    icon_button_sized(ui, icon, ICON_XL)
}

/// Draw a clickable icon button with custom size
pub fn icon_button_sized(ui: &mut egui::Ui, icon: Icon, size_val: f32) -> egui::Response {
    icon_button_sized_with_opacity(ui, icon, size_val, 1.0)
}

/// Draw a clickable icon button while fading only its paint. The allocated hit
/// target remains stable so proximity-revealed controls can still be reached.
pub fn icon_button_sized_with_opacity(
    ui: &mut egui::Ui,
    icon: Icon,
    size_val: f32,
    opacity: f32,
) -> egui::Response {
    let size = egui::vec2(size_val, size_val);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let opacity = opacity.clamp(0.0, 1.0);

    // 1. Background Hover Effect
    if response.hovered() {
        ui.painter().rect_filled(
            rect.shrink(2.0),
            4.0,
            ui.visuals().widgets.hovered.bg_fill.gamma_multiply(opacity),
        );
    }

    // 2. Determine Style
    let color = if response.hovered() {
        ui.visuals().widgets.hovered.fg_stroke.color
    } else {
        ui.visuals().widgets.inactive.fg_stroke.color
    };

    // 3. Paint
    render_icon_with_opacity(ui.painter(), rect, icon, color, opacity);

    response
}

/// Draw a static icon (for labels/headers)
pub fn draw_icon_static(ui: &mut egui::Ui, icon: Icon, size_override: Option<f32>) {
    let side = size_override.unwrap_or(ICON_MD);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let color = ui.visuals().text_color();
    render_icon(ui.painter(), rect, icon, color);
}

/// Render an `"X → Y"` label with the Material `line_end_arrow_notch` icon in
/// place of the arrow, laid out inline in the current (horizontal) ui. The text
/// is a localized string that uses `→` as the split point; falls back to a
/// plain styled label when there's no arrow. `decorate` styles each text half
/// identically (size/strong/color); `color` tints the arrow icon (defaults to
/// the ui text color).
pub fn arrow_label(
    ui: &mut egui::Ui,
    text: &str,
    color: Option<egui::Color32>,
    decorate: impl Fn(egui::RichText) -> egui::RichText,
) {
    match text.split_once('→') {
        Some((lhs, rhs)) => {
            ui.label(decorate(egui::RichText::new(lhs.trim())));
            let side = ICON_SM;
            let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
            let c = color.unwrap_or_else(|| ui.visuals().text_color());
            render_icon(ui.painter(), rect, Icon::LineEndArrowNotch, c);
            ui.label(decorate(egui::RichText::new(rhs.trim())));
        }
        None => {
            ui.label(decorate(egui::RichText::new(text)));
        }
    }
}

/// Paint an icon directly (for custom layouts where icon_button isn't suitable)
pub fn paint_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: egui::Color32) {
    render_icon(painter, rect, icon, color);
}

/// Map an AI/service provider id to its representative icon.
pub fn provider_icon(provider: &str) -> Icon {
    // Icon per provider, matching the Android settings dialog.
    match provider {
        "google" | "gemini-live" => Icon::AutoAwesome,
        "google-gtx" => Icon::Translate,
        "groq" => Icon::ElectricBolt,
        "openrouter" => Icon::Public,
        "nvidia" => Icon::Rocket,
        "ollama" => Icon::Terminal,
        "qrserver" => Icon::QrCode,
        "taalas" => Icon::Rocket,
        _ => Icon::Settings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS_DPI_TARGETS: &[u32] = &[
        11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 29, 30, 33, 34, 35, 38,
        40, 41, 42, 44, 45, 47, 50, 53, 54, 59, 60, 67,
    ];

    #[test]
    fn each_context_uploads_its_own_atlas_once_per_size() {
        for _ in 0..2 {
            let ctx = egui::Context::default();
            let atlas = icon_texture(&ctx, Icon::Folder, 16).0;
            assert_eq!(icon_texture(&ctx, Icon::History, 16).0, atlas);
            let manager = ctx.tex_manager();
            let textures = manager.read();
            assert_eq!(textures.meta(atlas).unwrap().name, "icon-atlas::16");
        }
    }

    #[test]
    fn generated_mapping_is_exhaustive_and_preserves_aliases() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("manifest.json")).unwrap();
        let sprites = manifest["sprites"].as_array().unwrap();
        assert_eq!(sprites.len(), ICON_SPRITE_COUNT);
        let mut generated = ALL_ICONS.iter();
        for (index, sprite) in sprites.iter().enumerate() {
            for name in sprite["variants"].as_array().unwrap() {
                let icon = generated.next().expect("missing generated variant");
                assert_eq!(format!("{icon:?}"), name.as_str().unwrap());
                assert_eq!(icon.sprite_index(), index, "{icon:?}");
            }
        }
        assert_eq!(generated.next(), None, "unexpected generated variant");
        assert_eq!(Icon::Copy.sprite_index(), Icon::CopySmall.sprite_index());
        assert_eq!(Icon::Copy.sprite_index(), Icon::CopyDisabled.sprite_index());
        assert_eq!(
            Icon::Delete.sprite_index(),
            Icon::DeleteLarge.sprite_index()
        );
    }

    #[test]
    fn atlas_rasterizer_covers_standard_windows_scaling() {
        assert!(ICON_VECTORS_DEFLATED.len() < 20_000);
        for &target in WINDOWS_DPI_TARGETS {
            let (side, mask) = native_mask(Icon::Settings, target);
            assert_eq!(side, target as usize);
            assert_eq!(mask.len(), side * side);
            assert!(mask.iter().any(|value| *value > 0));
        }
    }

    #[test]
    fn native_controls_reuse_nonempty_atlas_masks() {
        for icon in [Icon::Close, Icon::Check] {
            let (side, mask) = native_mask(icon, 24);
            assert_eq!(mask.len(), side * side);
            assert!(mask.iter().any(|value| *value > 0));
            assert!(mask.contains(&0));
        }
    }

    #[test]
    fn every_generated_cell_has_pixels_and_a_clear_gutter() {
        for pixels in [11_u32, 24, 33, 67] {
            let (width, _) = atlas_dimensions(pixels);
            let image = build_atlas(pixels);
            let cell = pixels + ICON_ATLAS_GUTTER * 2;
            for index in 0..ICON_SPRITE_COUNT as u32 {
                let x = (index % ICON_ATLAS_COLUMNS) * cell + ICON_ATLAS_GUTTER;
                let y = (index / ICON_ATLAS_COLUMNS) * cell + ICON_ATLAS_GUTTER;
                let alpha = |x: u32, y: u32| image.pixels[(y * width + x) as usize].a();
                assert!(
                    (y..y + pixels)
                        .any(|row| { (x..x + pixels).any(|column| alpha(column, row) != 0) })
                );
                assert!(
                    (x..x + pixels).all(|column| {
                        alpha(column, y - 1) == 0 && alpha(column, y + pixels) == 0
                    })
                );
                assert!(
                    (y..y + pixels)
                        .all(|row| { alpha(x - 1, row) == 0 && alpha(x + pixels, row) == 0 })
                );
            }
        }
    }

    #[test]
    fn star_colors_and_copy_disabled_art_remain_stable() {
        let requested = egui::Color32::from_rgb(12, 34, 56);
        assert_eq!(
            resolved_color(Icon::StarFilled, true, requested),
            egui::Color32::from_rgb(255, 193, 7)
        );
        assert_eq!(
            resolved_color(Icon::Star, false, requested),
            egui::Color32::from_rgb(110, 110, 110)
        );
        assert_eq!(resolved_color(Icon::Star, true, requested), requested);
        assert_eq!(Icon::CopyDisabled.sprite_index(), Icon::Copy.sprite_index());
    }
}
