//! Scratch buffers, wave-height rows, glade row profiles, and active span helpers for the lake.

use super::canvas::{HY, SharedTables, WATER_H, hash2, in_out_cubic, lerp, smooth, to_fx};

/// Rows over which the water comes from the horizon to the viewer's feet.
pub(super) const PERSPECTIVE_ROWS: f32 = 66.0;
const STEP_A: u32 = (0.85_f32 * 65536.0 + 0.5) as u32;
const STEP_B: u32 = (0.62_f32 * 65536.0 + 0.5) as u32;
const STEP_C: u32 = (0.44_f32 * 65536.0 + 0.5) as u32;

pub(super) struct LakeScratch {
    pub sky_row: Vec<u32>,
    pub center: [f32; WATER_H + 6],
    pub left: [f32; WATER_H + 6],
    pub right: [f32; WATER_H + 6],
    pub inv_left: [f32; WATER_H + 6],
    pub inv_right: [f32; WATER_H + 6],
    pub strength: [f32; WATER_H + 6],
    pub h_above: Vec<f32>,
    pub h_here: Vec<f32>,
    pub h_below: Vec<f32>,
}

impl LakeScratch {
    pub(super) fn new(w: usize) -> Self {
        Self {
            sky_row: vec![0; w],
            center: [0.0; WATER_H + 6],
            left: [0.0; WATER_H + 6],
            right: [0.0; WATER_H + 6],
            inv_left: [0.0; WATER_H + 6],
            inv_right: [0.0; WATER_H + 6],
            strength: [0.0; WATER_H + 6],
            h_above: vec![0.0; w + 2],
            h_here: vec![0.0; w + 2],
            h_below: vec![0.0; w + 2],
        }
    }
}

#[inline]
fn water_height(tables: &SharedTables, x: f32, r: f32, roll: f32, chop: f32) -> f32 {
    let a = tables.swell.sample(x * 0.85, r * 2.05 - roll);
    let b = tables
        .swell
        .sample(x * 0.62 + chop + 40.0, r * 3.1 - roll * 0.55 + 23.0)
        * 0.5;
    let c = tables.body.sample(x * 0.44, r * 0.95 - roll * 0.48);
    a + b + c
}

#[inline]
fn glade_breath(tables: &SharedTables, r: f32, t: f32, salt: f32) -> f32 {
    (tables.body.sample(r * 2.2 + salt * 7.0, t * 1.35 + salt) - 0.5) * 2.0
}

pub(super) fn fill_glade_profiles(
    scratch: &mut LakeScratch,
    tables: &SharedTables,
    cx: f32,
    t: f32,
    (roll, chop): (f32, f32),
    open: f32,
    seed: u32,
) {
    let scale = 0.26 + open * 0.74;
    let slot = (t * 0.95).floor() as i32;
    let slot_frac = smooth(0.0, 1.0, t * 0.95 - slot as f32);
    let drop_slot = (t * 1.4).floor() as i32;
    let drop_frac = t * 1.4 - drop_slot as f32;

    for ri in -2..(WATER_H as i32 + 3) {
        let i = (ri + 2) as usize;
        let rf = ri as f32;
        let rc = rf.max(0.0);
        let near = (rc / PERSPECTIVE_ROWS).min(1.0);
        let meander = (tables.body.sample(18.0, rc * 0.65 - roll * 0.45) - 0.5) * 4.2;
        let shimmer =
            0.36 + 0.64 * (0.5 + 0.5 * (rf * 1.73 + t * 4.2 + (rf * 0.61).sin() * 3.0).sin());
        let sx = cx + meander;
        let hx = water_height(tables, sx + 2.0, rc, roll, chop)
            - water_height(tables, sx - 2.0, rc, roll, chop);
        scratch.center[i] = cx + (rf * 0.80 + t * 2.8).sin() * 1.35 + meander * 0.65 + hx * 4.8;

        let base = (8.0 + near.powf(0.92) * 30.5) * scale * (0.55 + shimmer * 0.45);
        let pick_ext = |sl: i32| -> i8 {
            let h = hash2(ri, sl, seed + 5);
            if h < 0.085 {
                -1
            } else if h < 0.17 {
                1
            } else {
                0
            }
        };
        let pa = pick_ext(slot);
        let pb = pick_ext(slot + 1);
        let ext_l = lerp(
            if pa < 0 { 1.68 } else { 1.0 },
            if pb < 0 { 1.68 } else { 1.0 },
            slot_frac,
        );
        let ext_r = lerp(
            if pa > 0 { 1.68 } else { 1.0 },
            if pb > 0 { 1.68 } else { 1.0 },
            slot_frac,
        );
        let left = (base * (1.0 + glade_breath(tables, rf, t, 1.7) * 0.68)).max(1.5) * ext_l;
        let right = (base * (1.0 + glade_breath(tables, rf, t, 7.3) * 0.68)).max(1.5) * ext_r;
        scratch.left[i] = left;
        scratch.right[i] = right;
        scratch.inv_left[i] = 1.0 / (left * 1.44);
        scratch.inv_right[i] = 1.0 / (right * 1.44);

        let fade = 1.0 - in_out_cubic(((near - 0.50) / 0.44).clamp(0.0, 1.0));
        let thin = if near > 0.46 {
            let chance = (near - 0.46) * 0.95;
            let da = if hash2(ri, drop_slot, seed + 9) < chance {
                0.34
            } else {
                1.0
            };
            let db = if hash2(ri, drop_slot + 1, seed + 9) < chance {
                0.34
            } else {
                1.0
            };
            lerp(da, db, drop_frac)
        } else {
            1.0
        };
        let row_face = water_height(tables, sx, rc - 1.0, roll, chop)
            - water_height(tables, sx, rc + 1.0, roll, chop);
        let lit = (0.88 + row_face * 0.92 - near * 0.36).clamp(0.0, 1.0);
        let throat = 1.0 + (1.0 - smooth(0.0, 0.18, near)) * 0.38;
        scratch.strength[i] =
            (fade * thin * lit * (0.58 + shimmer * 0.42) * open * throat).clamp(0.0, 1.35);
    }
}

pub(super) fn fill_height_row(
    out: &mut [f32],
    tables: &SharedTables,
    r: f32,
    roll: f32,
    chop: f32,
    x0: usize,
    x1: usize,
) {
    let ra = tables.swell.row(r * 2.05 - roll);
    let rb = tables.swell.row(r * 3.1 - roll * 0.55 + 23.0);
    let rc = tables.body.row(r * 0.95 - roll * 0.48);
    let xf0 = x0 as f32 - 1.0;
    let mut ua = to_fx(xf0 * 0.85);
    let mut ub = to_fx(xf0 * 0.62 + chop + 40.0);
    let mut uc = to_fx(xf0 * 0.44);
    let (da, db, dc) = (&ra.data, &rb.data, &rc.data);
    let (ma, mb, mc) = (ra.mw, rb.mw, rc.mw);
    for slot in &mut out[x0..=x1] {
        let ia = (ua >> 16) as usize & ma;
        let fa = (ua & 0xFFFF) as f32 * (1.0 / 65536.0);
        let a = da[ia] + (da[ia + 1] - da[ia]) * fa;
        let ib = (ub >> 16) as usize & mb;
        let fb = (ub & 0xFFFF) as f32 * (1.0 / 65536.0);
        let b = db[ib] + (db[ib + 1] - db[ib]) * fb;
        let ic = (uc >> 16) as usize & mc;
        let fc = (uc & 0xFFFF) as f32 * (1.0 / 65536.0);
        let c = dc[ic] + (dc[ic + 1] - dc[ic]) * fc;
        *slot = a + b * 0.5 + c;
        ua = ua.wrapping_add(STEP_A);
        ub = ub.wrapping_add(STEP_B);
        uc = uc.wrapping_add(STEP_C);
    }
}

#[inline]
pub(super) fn height_row_span(
    row_lo: &[usize; WATER_H],
    row_hi: &[usize; WATER_H],
    hr: isize,
    w: usize,
) -> (usize, usize) {
    let mut lo = w + 1;
    let mut hi = 0_usize;
    for d in [hr - 1, hr, hr + 1] {
        if d >= 0 && (d as usize) < WATER_H {
            let i = d as usize;
            if row_lo[i] < w {
                if row_lo[i] < lo {
                    lo = row_lo[i];
                }
                let rhi = row_hi[i] + 2;
                if rhi > hi {
                    hi = rhi;
                }
            }
        }
    }
    if lo > hi { (0, 0) } else { (lo, hi) }
}

pub(super) struct RowSpans {
    pub lo: [usize; WATER_H],
    pub hi: [usize; WATER_H],
    pub glade_lo: [usize; WATER_H],
    pub glade_hi: [usize; WATER_H],
    pub shade_span: [f32; WATER_H],
    pub glade_span: [f32; WATER_H],
}

pub(super) fn compute_row_spans(
    scratch: &LakeScratch,
    cover: &[f32],
    veil_map: &[f32],
    w: usize,
    open: f32,
    in_exit_veil: bool,
    veil_cut: f32,
) -> RowSpans {
    let mut spans = RowSpans {
        lo: [w; WATER_H],
        hi: [0; WATER_H],
        glade_lo: [0; WATER_H],
        glade_hi: [0; WATER_H],
        shade_span: [0.0; WATER_H],
        glade_span: [0.0; WATER_H],
    };
    for dy in 0..WATER_H {
        let row = (HY + dy) * w;
        let gi = dy + 2;
        let axis = scratch.center[gi];
        let mut widest = 0.0_f32;
        for j in 0..5 {
            widest = widest.max(scratch.left[gi + j - 2].max(scratch.right[gi + j - 2]));
        }
        spans.shade_span[dy] = widest * 2.15 + 14.0;
        let gspan = widest * 1.62 + 8.0;
        spans.glade_span[dy] = gspan;
        let has_glade_row = open > 0.01 && dy < 66;
        let glade_lo = (axis - gspan - 0.5).floor().max(0.0) as usize;
        let glade_hi = ((axis + gspan).ceil() as usize).min(w - 1);
        spans.glade_lo[dy] = glade_lo;
        spans.glade_hi[dy] = glade_hi;
        let cover_row = &cover[row..row + w];
        let vrow = in_exit_veil.then(|| &veil_map[row..row + w]);
        let row_ok = |x: usize| {
            vrow.is_none_or(|vr| vr[x] >= veil_cut)
                && (cover_row[x] > 0.0 || (has_glade_row && x >= glade_lo && x <= glade_hi))
        };
        let mut x_lo = w;
        let mut x_hi = 0_usize;
        for x in 0..w {
            if row_ok(x) {
                x_lo = x;
                break;
            }
        }
        if x_lo < w {
            for x in (x_lo..w).rev() {
                if row_ok(x) {
                    x_hi = x;
                    break;
                }
            }
        }
        spans.lo[dy] = x_lo;
        spans.hi[dy] = x_hi;
    }
    spans
}
