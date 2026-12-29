//! Living rolling-swell lake reflection with a strictly centered moonglade / sunglade.
//!
//! Adapted from the `MarshGlade` / `MarshSurface` model (tiled fractal swell, body, and
//! mist fields, slope-shaded facets, row-wise independently bulging light dashes merged
//! with a `[1, 2, 6, 2, 1]` kernel, flank darkening, and 3-tier additive facet glitter),
//! layered over real-time mirrored sky/aurora luminescence with a waterline shimmer throat
//! and steep crest hairline highlights.

use super::canvas::{DrawCtx, HY, WATER_H, blend_px, lerp, mix_rgb, smooth, to_fx};
pub(super) use super::lake_grid::LakeScratch;
use super::lake_grid::{
    PERSPECTIVE_ROWS, compute_row_spans, fill_glade_profiles, fill_height_row, height_row_span,
};

const GLADE_SPREAD: [f32; 5] = [1.0, 2.0, 6.0, 2.0, 1.0];
const STEP_MIST: u32 = (0.34_f32 * 65536.0 + 0.5) as u32;
const STEP_BMIST: u32 = (0.26_f32 * 65536.0 + 0.5) as u32;

#[inline]
fn rgb3(col: u32) -> (i32, i32, i32) {
    (
        (col & 0xFF) as i32,
        ((col >> 8) & 0xFF) as i32,
        ((col >> 16) & 0xFF) as i32,
    )
}

pub(super) fn draw_living_lake(
    dc: &mut DrawCtx<'_>,
    scratch: &mut LakeScratch,
    cover: &[f32],
    veil_map: &[f32],
    veil_p: f32,
    t: f32,
    glade_open: f32,
) {
    let DrawCtx {
        w,
        cx,
        color,
        light,
        pal,
        tables,
        ..
    } = dc;
    let (w, cx) = (*w, *cx);
    let is_day = !pal.is_night;
    let roll = t * 1.65;
    let chop = t * 0.85;
    let mist_drift = t * 4.8;
    let in_exit_veil = !veil_map.is_empty() && veil_p > -0.02;
    let veil_cut = veil_p - 0.02;

    let sky_light_q = (if is_day { 0.48_f32 } else { 0.94_f32 } * 256.0 + 0.5) as u32;
    let tint_k = if is_day { 0.58 } else { 0.72 };
    let fr_q = ((1.0 - tint_k + tint_k * (pal.glade_soft & 0xFF) as f32 * (1.0 / 255.0)) * 256.0
        + 0.5) as u32;
    let fg_q = ((1.0 - tint_k + tint_k * ((pal.glade_soft >> 8) & 0xFF) as f32 * (1.0 / 255.0))
        * 256.0
        + 0.5) as u32;
    let fb_q = ((1.0 - tint_k + tint_k * ((pal.glade_soft >> 16) & 0xFF) as f32 * (1.0 / 255.0))
        * 256.0
        + 0.5) as u32;
    let (crest_r, crest_g, crest_b) = rgb3(pal.sea_crest);
    let (deep_r, deep_g, deep_b) = rgb3(pal.sea_deep);
    let (mist_r, mist_g, mist_b) = rgb3(pal.lake_mist);
    let (gs_r, gs_g, gs_b) = rgb3(pal.glade_soft);
    let (gw_r, gw_g, gw_b) = rgb3(pal.glade_warm);
    let (gc_r, gc_g, gc_b) = rgb3(pal.glade_core);
    let mut last_src_y = usize::MAX;

    let open = glade_open.clamp(0.0, 1.0);
    fill_glade_profiles(scratch, tables, cx, t, (roll, chop), open, pal.seed);

    let shade_k = if is_day { 0.24 } else { 0.48 } * open;
    let soft_gain = if is_day { 0.58 } else { 0.66 };
    let mid_gain = if is_day { 0.94 } else { 1.02 };
    let mid_light_k = if is_day { 0.24 } else { 0.42 };
    let hi_light_k = if is_day { 0.32 } else { 0.64 };
    let crest_cap = if is_day { 0.34 } else { 0.28 };
    let mist_cap = if is_day { 0.30 } else { 0.20 };
    macro_rules! cap255 {
        ($r:ident, $g:ident, $b:ident) => {
            if $r > 255 {
                $r = 255;
            }
            if $g > 255 {
                $g = 255;
            }
            if $b > 255 {
                $b = 255;
            }
        };
    }
    macro_rules! mix_to {
        ($cr:ident, $cg:ident, $cb:ident, $tr:expr, $tg:expr, $tb:expr, $ti:expr) => {
            let ti = $ti;
            $cr += ($tr - $cr) * ti >> 8;
            $cg += ($tg - $cg) * ti >> 8;
            $cb += ($tb - $cb) * ti >> 8;
        };
    }
    macro_rules! add_q {
        ($cr:ident, $cg:ident, $cb:ident, $ar:expr, $ag:expr, $ab:expr, $q:expr) => {
            let q = $q;
            $cr += ($ar * q + 128) >> 8;
            $cg += ($ag * q + 128) >> 8;
            $cb += ($ab * q + 128) >> 8;
        };
    }
    let mut last_dy: isize = -99;
    let spans = compute_row_spans(scratch, cover, veil_map, w, open, in_exit_veil, veil_cut);

    for dy in 0..WATER_H {
        let x_lo = spans.lo[dy];
        if x_lo == w {
            continue;
        }
        let x_hi = spans.hi[dy];
        let y = HY + dy;
        let row = y * w;
        let gi = dy + 2;
        let axis = scratch.center[gi];
        let shade_span = spans.shade_span[dy];
        let inv_shade_span = 1.0 / shade_span;
        let glade_span = spans.glade_span[dy];
        let has_glade_row = open > 0.01 && dy < 66;
        let glade_lo = spans.glade_lo[dy];
        let glade_hi = spans.glade_hi[dy];
        let cover_row = &cover[row..row + w];

        let dy_i = dy as isize;
        let dy_f = dy as f32;
        if last_dy + 1 == dy_i {
            std::mem::swap(&mut scratch.h_above, &mut scratch.h_here);
            std::mem::swap(&mut scratch.h_here, &mut scratch.h_below);
            let (hx0, hx1) = height_row_span(&spans.lo, &spans.hi, dy_i + 1, w);
            fill_height_row(
                &mut scratch.h_below,
                tables,
                (dy + 1) as f32,
                roll,
                chop,
                hx0,
                hx1,
            );
        } else if last_dy + 2 == dy_i {
            std::mem::swap(&mut scratch.h_above, &mut scratch.h_below);
            let (hx0, hx1) = height_row_span(&spans.lo, &spans.hi, dy_i, w);
            fill_height_row(&mut scratch.h_here, tables, dy_f, roll, chop, hx0, hx1);
            let (bx0, bx1) = height_row_span(&spans.lo, &spans.hi, dy_i + 1, w);
            fill_height_row(
                &mut scratch.h_below,
                tables,
                (dy + 1) as f32,
                roll,
                chop,
                bx0,
                bx1,
            );
        } else {
            let (ax0, ax1) = height_row_span(&spans.lo, &spans.hi, dy_i - 1, w);
            fill_height_row(
                &mut scratch.h_above,
                tables,
                dy_f - 1.0,
                roll,
                chop,
                ax0,
                ax1,
            );
            let (hx0, hx1) = height_row_span(&spans.lo, &spans.hi, dy_i, w);
            fill_height_row(&mut scratch.h_here, tables, dy_f, roll, chop, hx0, hx1);
            let (bx0, bx1) = height_row_span(&spans.lo, &spans.hi, dy_i + 1, w);
            fill_height_row(
                &mut scratch.h_below,
                tables,
                (dy + 1) as f32,
                roll,
                chop,
                bx0,
                bx1,
            );
        }
        last_dy = dy_i;

        let src_y = ((HY as i32 - 1) - (dy_f.powf(1.12) * 1.24).floor() as i32)
            .clamp(2, (HY - 1) as i32) as usize;
        if src_y != last_src_y {
            let src_row = src_y * w;
            let crow = &color[src_row..src_row + w];
            let lrow = &light[src_row..src_row + w];
            let srow = &mut scratch.sky_row;
            for x in 0..w {
                let l = lrow[x];
                let base = crow[x];
                let (sr, sg, sb) = if l == 0 {
                    (base & 0xFF, (base >> 8) & 0xFF, (base >> 16) & 0xFF)
                } else {
                    (
                        ((base & 0xFF) + (((l & 0xFF) * sky_light_q + 128) >> 8)).min(255),
                        (((base >> 8) & 0xFF) + ((((l >> 8) & 0xFF) * sky_light_q + 128) >> 8))
                            .min(255),
                        (((base >> 16) & 0xFF) + ((((l >> 16) & 0xFF) * sky_light_q + 128) >> 8))
                            .min(255),
                    )
                };
                let r = (sr * fr_q) >> 8;
                let g = (sg * fg_q) >> 8;
                let b = (sb * fb_q) >> 8;
                srow[x] = 0xFF00_0000 | (b << 16) | (g << 8) | r;
            }
            last_src_y = src_y;
        }

        let near = (dy_f / PERSPECTIVE_ROWS).min(1.0);
        let base_water = mix_rgb(pal.sea_mid, pal.sea_deep, smooth(0.0, 0.58, near));
        let (bwr, bwg, bwb) = rgb3(base_water);
        let refl_q = (if is_day {
            lerp(0.54, 0.14, near.powf(0.65))
        } else {
            lerp(0.62, 0.16, near.powf(0.68))
        } * 256.0) as i32;
        let crest_fade = 1.0 - near * 0.45;
        let disp_scale = 4.2 + near * 11.5;
        // Calm, dark water behind the title block.
        let footer_velvet = smooth(18.0, 34.0, dy_f) * if is_day { 0.52 } else { 0.62 };
        let footer_ease = 1.0 - smooth(21.0, 32.0, dy_f) * 0.80;

        let mist_env = smooth(0.0, 4.0, dy_f) * smooth(32.0, 8.0, dy_f);
        let mist_rows = (mist_env > 0.01).then(|| {
            (
                tables.mist.row(dy_f * 0.72),
                tables.body.row(dy_f * 0.48 + 9.0 - t * 0.2),
            )
        });
        let mut mist_u = to_fx((x_lo as f32 - mist_drift) * 0.34);
        let mut bmist_u = to_fx(x_lo as f32 * 0.26 + 17.0);
        let row_wave = (dy_f * 0.55 - t * 2.6).sin() * (0.45 + near * 1.4);
        let max_sx = (w - 1) as f32;
        let throat_row_k = if dy < 7 {
            (1.0 - dy_f / 7.0) * open * 0.44
        } else {
            0.0
        };
        let sky_row = &scratch.sky_row;
        let out_c = &mut color[row..row + w];
        let out_l = &mut light[row..row + w];
        let ha = &scratch.h_above;
        let hh = &scratch.h_here;
        let hb = &scratch.h_below;
        let vrow = in_exit_veil.then(|| &veil_map[row..row + w]);

        for x in x_lo..=x_hi {
            let in_glade_x = has_glade_row && x >= glade_lo && x <= glade_hi;
            let active =
                (cover_row[x] > 0.0 || in_glade_x) && vrow.is_none_or(|vr| vr[x] >= veil_cut);
            if !active {
                mist_u = mist_u.wrapping_add(STEP_MIST);
                bmist_u = bmist_u.wrapping_add(STEP_BMIST);
                continue;
            }
            let xf = x as f32;
            let face = ha[x + 1] - hb[x + 1] + (hh[x] - hh[x + 2]) * 0.34;
            let sx_f = xf + face * disp_scale + row_wave;
            let sx_r = if sx_f < 0.0 {
                0
            } else if sx_f >= max_sx {
                w - 1
            } else {
                (sx_f + 0.5) as usize
            };
            let sc = sky_row[sx_r];
            let mut cr = bwr + ((((sc & 0xFF) as i32 - bwr) * refl_q) >> 8);
            let mut cg = bwg + (((((sc >> 8) & 0xFF) as i32 - bwg) * refl_q) >> 8);
            let mut cb = bwb + (((((sc >> 16) & 0xFF) as i32 - bwb) * refl_q) >> 8);

            if face > 0.16 {
                let raw = (face - 0.16) * 0.52;
                mix_to!(
                    cr,
                    cg,
                    cb,
                    crest_r,
                    crest_g,
                    crest_b,
                    ((if raw > crest_cap { crest_cap } else { raw }) * crest_fade * 256.0) as i32
                );
            } else if face < -0.18 {
                let raw = (-face - 0.18) * 0.58;
                mix_to!(
                    cr,
                    cg,
                    cb,
                    deep_r,
                    deep_g,
                    deep_b,
                    ((if raw > 0.42 { 0.42 } else { raw }) * 256.0) as i32
                );
            }

            if let Some((mr, br)) = &mist_rows {
                let im = (mist_u >> 16) as usize & mr.mw;
                let fm = (mist_u & 0xFFFF) as f32 * (1.0 / 65536.0);
                let mv = mr.data[im] + (mr.data[im + 1] - mr.data[im]) * fm;
                let ib = (bmist_u >> 16) as usize & br.mw;
                let fb = (bmist_u & 0xFFFF) as f32 * (1.0 / 65536.0);
                let bv = br.data[ib] + (br.data[ib + 1] - br.data[ib]) * fb;
                let m = (mv - 0.5) + (bv - 0.5) * 0.5;
                if m > 0.06 {
                    let dx = if xf < cx { cx - xf } else { xf - cx };
                    let cu = ((dx - 18.0) * (1.0 / 74.0)).clamp(0.0, 1.0);
                    let cove = 0.48 + 0.52 * (cu * cu * (3.0 - 2.0 * cu));
                    let raw = (m - 0.06) * 0.58;
                    mix_to!(
                        cr,
                        cg,
                        cb,
                        mist_r,
                        mist_g,
                        mist_b,
                        ((if raw > mist_cap { mist_cap } else { raw }) * mist_env * cove * 256.0)
                            as i32
                    );
                }
            }
            mist_u = mist_u.wrapping_add(STEP_MIST);
            bmist_u = bmist_u.wrapping_add(STEP_BMIST);

            if open > 0.01 {
                let da = xf + 0.5 - axis;
                let dist_axis = if da < 0.0 { -da } else { da };
                if dist_axis < shade_span {
                    mix_to!(
                        cr,
                        cg,
                        cb,
                        deep_r,
                        deep_g,
                        deep_b,
                        ((1.0 - dist_axis * inv_shade_span) * shade_k * 256.0) as i32
                    );
                }
                if throat_row_k > 0.0 && dist_axis < 34.0 {
                    let tu = 1.0 - dist_axis * (1.0 / 34.0);
                    let fm = (face + 0.6).clamp(0.0, 1.0);
                    add_q!(
                        cr,
                        cg,
                        cb,
                        gw_r,
                        gw_g,
                        gw_b,
                        (throat_row_k * (tu * tu) * (0.42 + 0.58 * fm) * 256.0 + 0.5) as i32
                    );
                    cap255!(cr, cg, cb);
                }
                if dist_axis < glade_span {
                    let mut sum = 0.0_f32;
                    for (j, &weight) in GLADE_SPREAD.iter().enumerate() {
                        let k = gi + j - 2;
                        let st = scratch.strength[k];
                        if st <= 0.004 {
                            continue;
                        }
                        let d = xf + 0.5 - scratch.center[k];
                        let (ad, inv_reach) = if d < 0.0 {
                            (-d, scratch.inv_left[k])
                        } else {
                            (d, scratch.inv_right[k])
                        };
                        let u = ad * inv_reach;
                        if u < 1.0 {
                            sum += weight * (1.0 - u) * st;
                        }
                    }
                    let (mut lr, mut lg, mut lb) = (0_i32, 0_i32, 0_i32);
                    let mut l = sum * (1.0 / 9.0);
                    if l > 1.08 {
                        l = 1.08;
                    }
                    if l > 0.008 {
                        let facet = (0.74 + (face + 0.22) * 0.86).clamp(0.32, 1.42);
                        l = (l * facet * footer_ease).clamp(0.0, 1.0);
                        add_q!(
                            cr,
                            cg,
                            cb,
                            gs_r,
                            gs_g,
                            gs_b,
                            (l * (2.0 - l) * soft_gain * 256.0 + 0.5) as i32
                        );
                        if l > 0.33 {
                            let d_mid = l - 0.33;
                            add_q!(
                                cr,
                                cg,
                                cb,
                                gw_r,
                                gw_g,
                                gw_b,
                                (d_mid * mid_gain * 256.0 + 0.5) as i32
                            );
                            add_q!(
                                lr,
                                lg,
                                lb,
                                gs_r,
                                gs_g,
                                gs_b,
                                (d_mid * mid_light_k * 256.0 + 0.5) as i32
                            );
                        }
                        if l > 0.64 {
                            let d_hi = l - 0.64;
                            add_q!(
                                cr,
                                cg,
                                cb,
                                gc_r,
                                gc_g,
                                gc_b,
                                (d_hi * 2.55 * 256.0 + 0.5) as i32
                            );
                            add_q!(
                                lr,
                                lg,
                                lb,
                                gw_r,
                                gw_g,
                                gw_b,
                                (d_hi * hi_light_k * 256.0 + 0.5) as i32
                            );
                        }
                        cap255!(cr, cg, cb);
                    }
                    if face > 0.24 && near < 0.68 && scratch.strength[gi] > 0.16 {
                        let reach_here = if xf + 0.5 < axis {
                            scratch.left[gi]
                        } else {
                            scratch.right[gi]
                        };
                        let denom = reach_here * 1.58;
                        let flank_u = dist_axis / if denom < 4.0 { 4.0 } else { denom };
                        if flank_u > 0.45 && flank_u < 1.0 {
                            let ft = ((face - 0.24) * (1.0 / 0.28)).clamp(0.0, 1.0);
                            let sk = (1.0 - flank_u)
                                * (ft * ft * (3.0 - 2.0 * ft))
                                * scratch.strength[gi]
                                * footer_ease;
                            if sk > 0.08 {
                                add_q!(
                                    cr,
                                    cg,
                                    cb,
                                    gw_r,
                                    gw_g,
                                    gw_b,
                                    (sk * 1.15 * 256.0 + 0.5) as i32
                                );
                                cap255!(cr, cg, cb);
                                add_q!(
                                    lr,
                                    lg,
                                    lb,
                                    gc_r,
                                    gc_g,
                                    gc_b,
                                    (sk * 0.45 * 256.0 + 0.5) as i32
                                );
                            }
                        }
                    }
                    if (lr | lg | lb) != 0 {
                        let dst = out_l[x];
                        let (mut r, mut g, mut b) = (
                            (dst & 0xFF) as i32 + lr,
                            ((dst >> 8) & 0xFF) as i32 + lg,
                            ((dst >> 16) & 0xFF) as i32 + lb,
                        );
                        cap255!(r, g, b);
                        out_l[x] = ((b as u32) << 16) | ((g as u32) << 8) | r as u32;
                    }
                }
            }

            if footer_velvet > 0.005 {
                let dcx = if xf < cx { cx - xf } else { xf - cx };
                if dcx < 128.0 {
                    let vu = ((128.0 - dcx) * (1.0 / 66.0)).clamp(0.0, 1.0);
                    mix_to!(
                        cr,
                        cg,
                        cb,
                        deep_r,
                        deep_g,
                        deep_b,
                        (footer_velvet * (vu * vu * (3.0 - 2.0 * vu)) * 256.0) as i32
                    );
                }
            }
            out_c[x] = 0xFF00_0000 | ((cb as u32) << 16) | ((cg as u32) << 8) | cr as u32;
        }
    }

    let edge_span = (w as f32 * 0.34).max(84.0);
    let hrow = HY * w;
    for x in 0..w {
        if in_exit_veil && veil_map[hrow + x] < veil_cut {
            continue;
        }
        let center = smooth(edge_span, 0.0, (x as f32 - cx).abs());
        let c = if center > 0.42 {
            pal.glade_warm
        } else {
            pal.glade_soft
        };
        blend_px(
            color,
            hrow + x,
            c,
            (0.08 + center * 0.38) * (0.4 + 0.6 * open),
        );
    }
}
