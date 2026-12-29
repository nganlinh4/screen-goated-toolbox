//! Compact pure-Rust analytical non-zero winding rasterizer for build-time
//! quantized icon vector bytecode (`icon-vectors.bin`). Zero `unsafe`, no SVG
//! parser in the signed host.

use flate2::read::DeflateDecoder;
use std::io::Read as _;

pub(crate) const COORD_SCALE: f32 = 30_000.0;
pub(crate) const OP_CLOSE: u8 = 0;
pub(crate) const OP_MOVE_TO: u8 = 1;
pub(crate) const OP_LINE_TO: u8 = 2;
pub(crate) const OP_QUAD_TO: u8 = 3;
pub(crate) const OP_CUBIC_TO: u8 = 4;

/// Decompress `icon-vectors.bin` into per-sprite bytecode slices.
pub(crate) fn decode_vector_pack(deflated: &[u8], expected_count: usize) -> Vec<Vec<u8>> {
    let mut raw = Vec::new();
    DeflateDecoder::new(deflated)
        .read_to_end(&mut raw)
        .expect("generated icon vector pack inflates");
    assert!(raw.len() >= 2, "truncated icon vector header");
    let count = u16::from_le_bytes([raw[0], raw[1]]) as usize;
    assert_eq!(
        count, expected_count,
        "icon vector pack sprite count mismatch"
    );
    let mut offset = 2;
    let mut sprites = Vec::with_capacity(count);
    for _ in 0..count {
        let len = u16::from_le_bytes([raw[offset], raw[offset + 1]]) as usize;
        offset += 2;
        sprites.push(raw[offset..offset + len].to_vec());
        offset += len;
    }
    assert_eq!(offset, raw.len(), "trailing bytes in icon vector pack");
    sprites
}

/// Rasterize one sprite's quantized path bytecode into a `pixels x pixels` L8 alpha mask.
pub(crate) fn rasterize_alpha(cmds: &[u8], pixels: u32) -> Vec<u8> {
    let size = pixels as usize;
    if size == 0 {
        return Vec::new();
    }
    let scale = pixels as f32 / COORD_SCALE;
    let mut rast = ScanlineRasterizer::new(size);
    let mut cursor = 0_usize;
    let mut start = (0.0_f32, 0.0_f32);
    let mut current = (0.0_f32, 0.0_f32);
    let mut has_contour = false;

    while cursor < cmds.len() {
        let op = cmds[cursor];
        cursor += 1;
        match op {
            OP_CLOSE => {
                if has_contour {
                    rast.line(current.0, current.1, start.0, start.1);
                    current = start;
                    has_contour = false;
                }
            }
            OP_MOVE_TO => {
                if has_contour {
                    rast.line(current.0, current.1, start.0, start.1);
                }
                let p = read_point(cmds, &mut cursor, scale);
                start = p;
                current = p;
                has_contour = true;
            }
            OP_LINE_TO => {
                let p = read_point(cmds, &mut cursor, scale);
                rast.line(current.0, current.1, p.0, p.1);
                current = p;
            }
            OP_QUAD_TO => {
                let c = read_point(cmds, &mut cursor, scale);
                let p = read_point(cmds, &mut cursor, scale);
                rast.quad(current, c, p);
                current = p;
            }
            OP_CUBIC_TO => {
                let c1 = read_point(cmds, &mut cursor, scale);
                let c2 = read_point(cmds, &mut cursor, scale);
                let p = read_point(cmds, &mut cursor, scale);
                rast.cubic(current, c1, c2, p);
                current = p;
            }
            other => panic!("unknown icon vector opcode {other}"),
        }
    }
    if has_contour {
        rast.line(current.0, current.1, start.0, start.1);
    }
    rast.finish()
}

fn read_point(cmds: &[u8], cursor: &mut usize, scale: f32) -> (f32, f32) {
    let x = i16::from_le_bytes([cmds[*cursor], cmds[*cursor + 1]]) as f32 * scale;
    let y = i16::from_le_bytes([cmds[*cursor + 2], cmds[*cursor + 3]]) as f32 * scale;
    *cursor += 4;
    (x, y)
}

struct ScanlineRasterizer {
    size: usize,
    stride: usize,
    deltas: Vec<f32>,
}

impl ScanlineRasterizer {
    fn new(size: usize) -> Self {
        let stride = size + 1;
        Self {
            size,
            stride,
            deltas: vec![0.0; size * stride],
        }
    }

    fn quad(&mut self, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)) {
        let dev_x = p0.0 - 2.0 * p1.0 + p2.0;
        let dev_y = p0.1 - 2.0 * p1.1 + p2.1;
        let dev = (dev_x * dev_x + dev_y * dev_y).sqrt();
        let steps = (dev * 1.5).sqrt().ceil().clamp(1.0, 64.0) as u32;
        let inv = 1.0 / steps as f32;
        let mut prev = p0;
        for step in 1..=steps {
            let t = step as f32 * inv;
            let u = 1.0 - t;
            let next = (
                u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0,
                u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1,
            );
            self.line(prev.0, prev.1, next.0, next.1);
            prev = next;
        }
    }

    fn cubic(&mut self, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) {
        let d1x = p0.0 - 2.0 * p1.0 + p2.0;
        let d1y = p0.1 - 2.0 * p1.1 + p2.1;
        let d2x = p1.0 - 2.0 * p2.0 + p3.0;
        let d2y = p1.1 - 2.0 * p2.1 + p3.1;
        let dev = (d1x * d1x + d1y * d1y).max(d2x * d2x + d2y * d2y).sqrt();
        let steps = (dev * 2.5).sqrt().ceil().clamp(1.0, 96.0) as u32;
        let inv = 1.0 / steps as f32;
        let mut prev = p0;
        for step in 1..=steps {
            let t = step as f32 * inv;
            let u = 1.0 - t;
            let next = (
                u * u * u * p0.0
                    + 3.0 * u * u * t * p1.0
                    + 3.0 * u * t * t * p2.0
                    + t * t * t * p3.0,
                u * u * u * p0.1
                    + 3.0 * u * u * t * p1.1
                    + 3.0 * u * t * t * p2.1
                    + t * t * t * p3.1,
            );
            self.line(prev.0, prev.1, next.0, next.1);
            prev = next;
        }
    }

    fn line(&mut self, mut x0: f32, mut y0: f32, mut x1: f32, mut y1: f32) {
        if (y1 - y0).abs() <= f32::EPSILON {
            return;
        }
        let dir = if y1 > y0 { 1.0_f32 } else { -1.0_f32 };
        if dir < 0.0 {
            std::mem::swap(&mut x0, &mut x1);
            std::mem::swap(&mut y0, &mut y1);
        }
        let max_y = self.size as f32;
        if y1 <= 0.0 || y0 >= max_y {
            return;
        }
        let dx_dy = (x1 - x0) / (y1 - y0);
        if y0 < 0.0 {
            x0 += -y0 * dx_dy;
            y0 = 0.0;
        }
        if y1 > max_y {
            x1 += (max_y - y1) * dx_dy;
            y1 = max_y;
        }

        let mut y = y0;
        let mut x = x0;
        let row_end = (y1.ceil() as usize).min(self.size);
        let mut row = (y0.floor() as usize).min(self.size.saturating_sub(1));
        while row < row_end && y < y1 {
            let next_y = ((row + 1) as f32).min(y1);
            let next_x = if next_y >= y1 {
                x1
            } else {
                x0 + (next_y - y0) * dx_dy
            };
            self.rasterize_row_segment(row, x, y, next_x, next_y, dir);
            x = next_x;
            y = next_y;
            row += 1;
        }
    }

    fn rasterize_row_segment(&mut self, row: usize, x0: f32, y0: f32, x1: f32, y1: f32, dir: f32) {
        let dy = y1 - y0;
        if dy <= 0.0 {
            return;
        }
        let row_off = row * self.stride;
        let max_x = self.size as f32;
        let (left_x, right_x) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
        if right_x <= 0.0 {
            self.deltas[row_off] += dir * dy;
            return;
        }
        if left_x >= max_x {
            return;
        }
        if (right_x - left_x) <= 1e-6 {
            let col = (left_x.floor() as usize).min(self.size - 1);
            let frac = (left_x - col as f32).clamp(0.0, 1.0);
            let w = dir * dy;
            self.deltas[row_off + col] += w * (1.0 - frac);
            self.deltas[row_off + col + 1] += w * frac;
            return;
        }

        let inv_dx = 1.0 / (right_x - left_x);
        if left_x < 0.0 {
            let sub_dy = dy * (0.0 - left_x) * inv_dx;
            self.deltas[row_off] += dir * sub_dy;
        }
        let start_col = left_x.max(0.0).floor() as usize;
        let end_col = right_x.min(max_x).ceil() as usize;
        for col in start_col..end_col.min(self.size) {
            let seg_l = left_x.max(col as f32);
            let seg_r = right_x.min((col + 1) as f32);
            if seg_r <= seg_l {
                continue;
            }
            let sub_dy = dy * (seg_r - seg_l) * inv_dx;
            let mid = 0.5 * (seg_l + seg_r) - col as f32;
            let w = dir * sub_dy;
            self.deltas[row_off + col] += w * (1.0 - mid);
            self.deltas[row_off + col + 1] += w * mid;
        }
    }

    fn finish(self) -> Vec<u8> {
        let mut alpha = vec![0_u8; self.size * self.size];
        for row in 0..self.size {
            let row_off = row * self.stride;
            let dst_off = row * self.size;
            let mut winding = 0.0_f32;
            for col in 0..self.size {
                winding += self.deltas[row_off + col];
                let cov = winding.abs().clamp(0.0, 1.0);
                alpha[dst_off + col] = (cov * 255.0 + 0.5) as u8;
            }
        }
        alpha
    }
}
