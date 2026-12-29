//! The darkness that falls over the real desktop while the disc is covered, and lifts
//! again as the scene parts.

use super::canvas::{T_ALIGN, lerp, mix_rgb, out_quad, over, smooth};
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
    let lifting = exit_elapsed.map_or(1.0, |e| 1.0 - smooth(0.14, 0.64, e));
    let shade = mix_rgb(pal.sky[0], pal.word_outline, 0.55);
    over(Color32::TRANSPARENT, shade, lit * lifting)
}

/// Blends two premultiplied dusk shades across a mood-switch wipe.
pub(super) fn blend_dusk(from: Color32, to: Color32, u: f32) -> Color32 {
    let k = out_quad(u);
    let ch = |a: u8, b: u8| {
        lerp(f32::from(a), f32::from(b), k)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_premultiplied(
        ch(from.r(), to.r()),
        ch(from.g(), to.g()),
        ch(from.b(), to.b()),
        ch(from.a(), to.a()),
    )
}

/// One cell of the scene over the shade behind it; both are premultiplied.
#[inline(always)]
pub(super) fn shaded(cell: Color32, dusk: Color32) -> Color32 {
    let a = cell.a();
    if a == 255 {
        return cell;
    }
    if cell == Color32::TRANSPARENT {
        return dusk;
    }
    let through = 255 - u32::from(a);
    let mix = |front: u8, back: u8| {
        (u32::from(front) + (u32::from(back) * through + 127) / 255).min(255) as u8
    };
    Color32::from_rgba_premultiplied(
        mix(cell.r(), dusk.r()),
        mix(cell.g(), dusk.g()),
        mix(cell.b(), dusk.b()),
        mix(a, dusk.a()),
    )
}
