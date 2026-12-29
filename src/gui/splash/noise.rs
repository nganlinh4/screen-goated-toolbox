//! Tiled multi-octave smooth value-noise field, pre-blended scanline rows, and integer hashing.

#[inline(always)]
fn fast_floor_i64(x: f64) -> i64 {
    let t = x as i64;
    if (t as f64) > x { t - 1 } else { t }
}

#[inline(always)]
fn fast_floor_f32(x: f32) -> (i32, f32) {
    let t = x as i32;
    let i = if (t as f32) > x { t - 1 } else { t };
    (i, x - i as f32)
}

#[inline(always)]
pub(super) fn hash2(a: i32, b: i32, seed: u32) -> f32 {
    let mut h = (a as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((b as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)) as f32 * (1.0 / 4_294_967_296.0)
}

#[inline]
fn hash4(a: i32, b: i32, c: u32, d: usize) -> f32 {
    hash2(a.wrapping_add((d as i32).wrapping_mul(97)), b, c)
}

/// Converts a float coordinate into 16.16 wrapping fixed-point for scanline lookups.
#[inline(always)]
pub(super) fn to_fx(u: f32) -> u32 {
    fast_floor_i64(f64::from(u) * 65536.0) as u32
}

/// Power-of-two tiling multi-octave smooth value-noise field.
pub(super) struct NoiseField {
    w: usize,
    mw: usize,
    mh: usize,
    data: Vec<f32>,
}

impl NoiseField {
    pub(super) fn bake(seed: u32, fw: usize, fh: usize, cells: &[usize]) -> Self {
        let mut data = vec![0.0_f32; fw * fh];
        let mut amp = 0.5_f32;
        let mut total = 0.0_f32;
        for &n in cells {
            let cs = fw as f32 / n as f32;
            let rows = (fh as f32 / cs).round().max(1.0) as usize;
            let ni = n as i32;
            let ri = rows as i32;
            for y in 0..fh {
                let gy = (y as f32 / fh as f32) * rows as f32;
                let iy = gy.floor() as i32;
                let v = gy - iy as f32;
                let sv = v * v * (3.0 - 2.0 * v);
                let y0 = iy.rem_euclid(ri);
                let y1 = (iy + 1).rem_euclid(ri);
                for x in 0..fw {
                    let gx = x as f32 / cs;
                    let ix = gx.floor() as i32;
                    let u = gx - ix as f32;
                    let su = u * u * (3.0 - 2.0 * u);
                    let x0 = ix.rem_euclid(ni);
                    let x1 = (ix + 1).rem_euclid(ni);
                    let a = hash4(x0, y0, seed, n);
                    let b = hash4(x1, y0, seed, n);
                    let c = hash4(x0, y1, seed, n);
                    let e = hash4(x1, y1, seed, n);
                    let top = a + (b - a) * su;
                    let bot = c + (e - c) * su;
                    data[y * fw + x] += (top + (bot - top) * sv) * amp;
                }
            }
            total += amp;
            amp *= 0.5;
        }
        let inv = 1.0 / total;
        for v in &mut data {
            *v *= inv;
        }
        Self {
            w: fw,
            mw: fw - 1,
            mh: fh - 1,
            data,
        }
    }

    #[inline(always)]
    pub(super) fn sample(&self, u: f32, v: f32) -> f32 {
        let (xi, fx) = fast_floor_f32(u);
        let (yi, fy) = fast_floor_f32(v);
        let x0 = xi as usize & self.mw;
        let x1 = xi.wrapping_add(1) as usize & self.mw;
        let y0 = (yi as usize & self.mh) * self.w;
        let y1 = (yi.wrapping_add(1) as usize & self.mh) * self.w;
        let a = self.data[y0 + x0];
        let b = self.data[y0 + x1];
        let c = self.data[y1 + x0];
        let e = self.data[y1 + x1];
        a + (b - a) * fx + (c - a + (a - b - c + e) * fx) * fy
    }

    /// Pre-blends the two adjacent rows for a constant `v`, turning scanline noise
    /// sampling into 1D lookups with a wrap-around sentinel at `data[w]`.
    pub(super) fn row(&self, v: f32) -> NoiseRow {
        debug_assert!(self.w <= 256);
        let (yi, fy) = fast_floor_f32(v);
        let y0 = (yi as usize & self.mh) * self.w;
        let y1 = (yi.wrapping_add(1) as usize & self.mh) * self.w;
        let mut data = [0.0_f32; 257];
        for (i, slot) in data.iter_mut().enumerate().take(self.w) {
            let a = self.data[y0 + i];
            let b = self.data[y1 + i];
            *slot = a + (b - a) * fy;
        }
        data[self.w] = data[0];
        NoiseRow { mw: self.mw, data }
    }
}

pub(super) struct NoiseRow {
    pub(super) mw: usize,
    pub(super) data: [f32; 257],
}

impl NoiseRow {
    #[inline(always)]
    pub(super) fn sample_fx(&self, u_fx: u32) -> f32 {
        let xi = (u_fx >> 16) as usize & self.mw;
        let fx = (u_fx & 0xFFFF) as f32 * (1.0 / 65536.0);
        let a = self.data[xi];
        let b = self.data[xi + 1];
        a + (b - a) * fx
    }
}

/// 1024-entry periodic sine lookup table with linear interpolation.
pub(super) struct SinLut {
    data: [f32; 1025],
}

impl SinLut {
    pub(super) fn new() -> Self {
        let mut data = [0.0_f32; 1025];
        for (i, slot) in data.iter_mut().enumerate().take(1024) {
            *slot = (i as f64 * (std::f64::consts::TAU / 1024.0)).sin() as f32;
        }
        data[1024] = data[0];
        Self { data }
    }

    #[inline(always)]
    pub(super) fn sample(&self, rad: f32) -> f32 {
        let scaled = f64::from(rad) * (1024.0 / std::f64::consts::TAU);
        let base = fast_floor_i64(scaled);
        let frac = (scaled - base as f64) as f32;
        let idx = base as usize & 1023;
        let a = self.data[idx];
        a + (self.data[idx + 1] - a) * frac
    }
}

/// Interpolated `x.powf(exp)` lookup over `[min_x, max_x]` with exact fallback outside.
pub(super) struct PowLut<const N: usize> {
    data: Vec<f32>,
    min_x: f32,
    max_x: f32,
    inv_step: f32,
    exp: f32,
}

impl<const N: usize> PowLut<N> {
    pub(super) fn new(exp: f32, min_x: f32, max_x: f32) -> Self {
        let span = max_x - min_x;
        let mut data = vec![0.0_f32; N + 1];
        for (i, slot) in data.iter_mut().enumerate().take(N) {
            let x = min_x + (i as f32 / N as f32) * span;
            *slot = x.powf(exp);
        }
        data[N] = max_x.powf(exp);
        Self {
            data,
            min_x,
            max_x,
            inv_step: N as f32 / span,
            exp,
        }
    }

    #[inline(always)]
    pub(super) fn sample(&self, x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x < self.min_x || x >= self.max_x {
            return x.powf(self.exp);
        }
        let pos = (x - self.min_x) * self.inv_step;
        let i = pos as usize;
        let frac = pos - i as f32;
        let a = self.data[i];
        a + (self.data[i + 1] - a) * frac
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_lut_stays_accurate_across_large_angles() {
        let lut = SinLut::new();
        for i in -5000..=5000 {
            let rad = i as f32 * 0.2;
            let err = (lut.sample(rad) - rad.sin()).abs();
            assert!(err < 1e-4, "rad={rad} err={err}");
        }
    }

    #[test]
    fn pow_lut_stays_accurate_over_domain() {
        let p056 = PowLut::<512>::new(0.56, 0.04, 2.5);
        let p040 = PowLut::<512>::new(0.40, 1.0, 6.0);
        let p094 = PowLut::<256>::new(0.94, 0.04, 2.5);
        for i in 0..=1000 {
            let x = i as f32 * 0.0025;
            assert!((p056.sample(x) - x.powf(0.56)).abs() < 2e-4, "p056 x={x}");
            assert!((p094.sample(x) - x.powf(0.94)).abs() < 2e-4, "p094 x={x}");
            let d = 1.0 + i as f32 * 0.005;
            assert!((p040.sample(d) - d.powf(0.40)).abs() < 2e-4, "p040 d={d}");
        }
    }
}
