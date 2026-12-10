//! Rounded frames as the Canvas preview draws them: their antialiased
//! coverage and Gaussian drop shadow. The webcam is a Canvas `roundRect`
//! with circular corners; the video frame path (videoFrameSurface.ts) turns
//! its corners with quadratic curves, which `quadratic` selects.

/// Shared by the compositor and webcam shaders.
pub(super) const ROUNDED_BOX_FUNCTIONS: &str = r#"
fn sd_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + r;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Distance from `pos` to the quadratic Bezier p0-p1-p2, solving the cubic
// for the nearest curve parameter in closed form (after Inigo Quilez).
fn sd_bezier(pos: vec2<f32>, p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>) -> f32 {
    let a = p1 - p0;
    let b = p0 - 2.0 * p1 + p2;
    let c = a * 2.0;
    let d = p0 - pos;
    let kk = 1.0 / dot(b, b);
    let kx = kk * dot(a, b);
    let ky = kk * (2.0 * dot(a, a) + dot(d, b)) / 3.0;
    let kz = kk * dot(d, a);
    let p = ky - kx * kx;
    let q = kx * (2.0 * kx * kx - 3.0 * ky) + kz;
    let h = q * q + 4.0 * p * p * p;
    if h >= 0.0 {
        let root = sqrt(h);
        let x = (vec2<f32>(root, -root) - q) * 0.5;
        let uv = sign(x) * pow(abs(x), vec2<f32>(1.0 / 3.0));
        let t = clamp(uv.x + uv.y - kx, 0.0, 1.0);
        return length(d + (c + b * t) * t);
    }
    let z = sqrt(-p);
    let v = acos(clamp(q / (p * z * 2.0), -1.0, 1.0)) / 3.0;
    let m = cos(v);
    let n = sin(v) * 1.732050808;
    let t = clamp(vec2<f32>(m + m, -n - m) * z - kx, vec2<f32>(0.0), vec2<f32>(1.0));
    return min(length(d + (c + b * t.x) * t.x), length(d + (c + b * t.y) * t.y));
}

// A frame path corner in corner-local coordinates: `inward` is the distance
// inside each of the two edges. The quadratic curve from (r, 0) to (0, r)
// with its control point on the corner is sqrt(u) + sqrt(v) = sqrt(r).
fn sd_quad_corner(inward: vec2<f32>, r: f32) -> f32 {
    let dist = sd_bezier(inward, vec2<f32>(r, 0.0), vec2<f32>(0.0), vec2<f32>(0.0, r));
    let inside = inward.x >= 0.0 && inward.y >= 0.0 && sqrt(inward.x) + sqrt(inward.y) >= sqrt(r);
    return select(dist, -dist, inside);
}

// Signed distance to a box whose corners are frame path quadratics.
fn sd_quad_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let inward = half - abs(p);
    if r <= 0.0 || inward.x >= r || inward.y >= r {
        return sd_box(p, half, 0.0);
    }
    return sd_quad_corner(inward, r);
}

// The share of a pixel inside a straight edge at signed distance `dist`
// from the pixel centre with unit normal `normal`: the exact area its
// half-plane cuts from the square pixel, as Skia's antialiasing measures.
fn edge_area(dist: f32, normal: vec2<f32>) -> f32 {
    let n = abs(normal);
    let a = max(n.x, n.y);
    let b = min(n.x, n.y);
    let s = 0.5 * (a + b) - dist;
    if s <= 0.0 {
        return 0.0;
    }
    if s >= a + b {
        return 1.0;
    }
    if s < b {
        return s * s / (2.0 * a * b);
    }
    if s > a {
        let rest = a + b - s;
        return 1.0 - rest * rest / (2.0 * a * b);
    }
    return (s - 0.5 * b) / a;
}

// Antialiased coverage of the pixel centred at `p` by a box of half-size
// `half` and corner radius `r`. Away from the corners the coverages of the
// two edges multiply, exactly as for a pixel-aligned rect.
fn box_coverage(p: vec2<f32>, half: vec2<f32>, r: f32, quadratic: bool) -> f32 {
    let inward = half - abs(p);
    if r <= 0.0 || inward.x >= r || inward.y >= r {
        let axes = clamp(inward + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        return axes.x * axes.y;
    }
    if quadratic {
        // sqrt(u) + sqrt(v) grows along (sqrt(v), sqrt(u)).
        var normal = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), inward.x < inward.y);
        if inward.x > 0.0 && inward.y > 0.0 {
            normal = normalize(sqrt(inward.yx));
        }
        return edge_area(sd_quad_corner(inward, r), normal);
    }
    let from_centre = vec2<f32>(r) - inward;
    return edge_area(length(from_centre) - r, normalize(from_centre));
}

// Abramowitz-Stegun 7.1.27; absolute error below 5e-4.
fn erf_approx(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    let a = abs(x);
    var r = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    r = r * r;
    return s - s / (r * r);
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (2.5066283 * sigma);
}

// One row `y` of the rounded box, blurred along x: the box spans
// [-curved, curved] on that row, and the Gaussian integrates in closed form.
fn rounded_box_shadow_row(
    x: f32,
    y: f32,
    sigma: f32,
    corner: f32,
    half: vec2<f32>,
    quadratic: bool
) -> f32 {
    // How far the row lies inside the box's edge, within the corner band,
    // and how far the corner curve pulls the row's ends in there.
    let w = clamp(half.y - abs(y), 0.0, corner);
    var pull = corner - sqrt(max(0.0, corner * corner - (corner - w) * (corner - w)));
    if quadratic {
        let root = sqrt(corner) - sqrt(w);
        pull = root * root;
    }
    let curved = half.x - pull;
    let integral = 0.5 + 0.5 * erf_approx((x + vec2<f32>(-curved, curved)) * (0.70710678 / sigma));
    return integral.y - integral.x;
}

// Canvas shadowBlur B blurs the shape's alpha with a Gaussian of sigma B / 2.
// The rounded box is blurred exactly along x and integrated numerically
// along y over +/-3 sigma of the rows the box covers.
fn rounded_box_shadow(
    p: vec2<f32>,
    half: vec2<f32>,
    corner: f32,
    sigma: f32,
    quadratic: bool
) -> f32 {
    if sigma < 0.01 {
        return box_coverage(p, half, corner, quadratic);
    }
    let start = clamp(-3.0 * sigma, p.y - half.y, p.y + half.y);
    let end = clamp(3.0 * sigma, p.y - half.y, p.y + half.y);
    let step = (end - start) / 8.0;
    var y = start + step * 0.5;
    var coverage = 0.0;
    for (var i = 0; i < 8; i = i + 1) {
        coverage = coverage
            + rounded_box_shadow_row(p.x, p.y - y, sigma, corner, half, quadratic)
                * gaussian(y, sigma) * step;
        y = y + step;
    }
    return coverage;
}
"#;

pub(super) const COMPOSITOR_SHADER_FRAME_FUNCTIONS: &str = r#"
// Source-over of black at `alpha`, composited on encoded sRGB values as the
// Canvas preview does. `col` and the result are linear.
fn darken_srgb(col: vec4<f32>, alpha: f32) -> vec4<f32> {
    return vec4<f32>(
        srgb_decode(srgb_encode(col.rgb) * (1.0 - alpha)),
        col.a + alpha * (1.0 - col.a)
    );
}
"#;
