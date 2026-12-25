//! The darkness that falls over the real desktop while the disc is covered, and lifts
//! again as the scene parts.

use super::canvas::{T_ALIGN, T_VEIL_DELAY, T_VEIL_SPAN, lerp, mix_rgb, out_quad, over, smooth};
use super::palette::Palette;
use eframe::egui::Color32;

/// One premultiplied colour for the whole monitor.
pub(super) fn dusk(pal: &Palette, t: f32, exit_elapsed: Option<f32>) -> Color32 {
    // Totality is darkest; the ignited rim, or the sun, gives some light back.
    let (totality, settled) = if pal.is_night {
        (0.86, 0.72)
    } else {
        (0.62, 0.50)
    };
    let falling = totality * out_quad(t / T_ALIGN);
    let lit = lerp(falling, settled, smooth(T_ALIGN, T_ALIGN + 0.55, t));
    let lifting = exit_elapsed.map_or(1.0, |e| {
        1.0 - smooth(T_VEIL_DELAY, T_VEIL_DELAY + T_VEIL_SPAN * 0.75, e)
    });
    let shade = mix_rgb(pal.sky[0], pal.word_outline, 0.55);
    over(Color32::TRANSPARENT, shade, lit * lifting)
}

/// One cell of the scene over the shade behind it; both are premultiplied.
pub(super) fn shaded(cell: Color32, dusk: Color32) -> Color32 {
    let through = 255 - u32::from(cell.a());
    if through == 0 {
        return cell;
    }
    let mix = |front: u8, back: u8| {
        (u32::from(front) + (u32::from(back) * through + 127) / 255).min(255) as u8
    };
    Color32::from_rgba_premultiplied(
        mix(cell.r(), dusk.r()),
        mix(cell.g(), dusk.g()),
        mix(cell.b(), dusk.b()),
        mix(cell.a(), dusk.a()),
    )
}
