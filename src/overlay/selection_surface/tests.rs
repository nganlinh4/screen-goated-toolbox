use super::{
    damage::Damage,
    pixels::{Shade, dim_channels},
};
use windows::Win32::Foundation::RECT;

const SIZE: (i32, i32) = (96, 72);
const FULL: RECT = RECT {
    left: 0,
    top: 0,
    right: SIZE.0,
    bottom: SIZE.1,
};

fn source_pixels() -> Vec<u32> {
    (0..(SIZE.0 * SIZE.1) as u32)
        .map(|i| i.wrapping_mul(0x854f_3ab3))
        .collect()
}

#[test]
fn shading_matches_channel_math_in_every_lane_and_tail() {
    let source = source_pixels();
    for factor in 0..=256 {
        for len in [1, 3, 4, 5, 6, 7, 1027] {
            let mut actual = source[..len + 2].to_vec();
            let mut scalar = actual.clone();
            dim_channels::<false>(&mut scalar[1..=len], factor);
            dim_channels::<true>(&mut actual[1..=len], factor);
            assert_eq!(actual, scalar);
            assert_eq!(actual[0], source[0]);
            assert_eq!(actual[len + 1], source[len + 1]);
            for i in 1..=len {
                let dim = |shift: u32| ((((source[i] >> shift) & 255u32) * factor) >> 8) << shift;
                assert_eq!(actual[i], 0xff00_0000u32 | dim(16) | dim(8) | dim(0));
            }
        }
    }
}

fn full(source: &[u32], selection: Option<RECT>, shade: Shade) -> Vec<u32> {
    let mut result = source.to_vec();
    shade.paint(&mut result, SIZE.0, selection, Damage::full(SIZE).bounds);
    result
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn restoring_only_changed_bands_matches_a_full_frame() {
    let source = source_pixels();
    let areas = [
        None,
        Some(rect(20, 18, 45, 38)),
        Some(rect(20, 18, 82, 60)),
        Some(rect(8, 7, 88, 65)),
        Some(rect(35, 24, 62, 48)),
        Some(rect(1, 2, 94, 70)),
        Some(rect(-24, -15, 86, 67)),
        Some(rect(42, 13, 43, 55)),
        Some(rect(22, 64, 52, 66)),
        Some(rect(0, 0, 4, 4)),
        Some(rect(4, 0, 95, 72)),
        Some(FULL),
    ];
    for (prior_alpha, alpha) in [
        (1, 1),
        (100, 100),
        (120, 120),
        (255, 255),
        (120, 60),
        (25, 115),
    ] {
        let shade = Shade {
            frozen: true,
            alpha,
        };
        for before in areas {
            for after in areas {
                let fading = prior_alpha != alpha;
                if before == after && !fading {
                    continue;
                }
                let mut actual = full(
                    &source,
                    before,
                    Shade {
                        alpha: prior_alpha,
                        ..shade
                    },
                );
                let damage =
                    Damage::between(before, after, SIZE, fading).unwrap_or(Damage::full(SIZE));
                for part in damage.parts() {
                    for y in part.top..part.bottom {
                        let range =
                            (y * SIZE.0 + part.left) as usize..(y * SIZE.0 + part.right) as usize;
                        actual[range.clone()].copy_from_slice(&source[range]);
                    }
                    shade.paint(&mut actual, SIZE.0, after, part);
                }
                let expected = full(&source, after, shade);
                assert!(actual == expected, "{before:?} -> {after:?}, alpha={alpha}");
            }
        }
    }
}

#[test]
fn overlap_preserves_the_clear_interior_and_paints_each_changed_pixel_once() {
    let damage = Damage::between(Some(rect(2, 3, 93, 71)), Some(FULL), SIZE, false).unwrap();
    let mut hit = vec![false; (SIZE.0 * SIZE.1) as usize];
    for part in damage.parts() {
        for y in part.top..part.bottom {
            for x in part.left..part.right {
                assert!(!std::mem::replace(
                    &mut hit[(y * SIZE.0 + x) as usize],
                    true
                ));
            }
        }
    }
    assert!(hit[0] && hit[hit.len() - 1]);
    assert!(!hit[(SIZE.0 * 35 + 48) as usize]);
}

#[test]
fn thin_and_partly_offscreen_selection_borders_stay_in_their_own_rows() {
    let source = vec![0x2020_2020; (SIZE.0 * SIZE.1) as usize];
    for frozen in [true, false] {
        let shade = Shade { frozen, alpha: 120 };
        let base = full(&source, None, shade);
        let row = (35 * SIZE.0) as usize;
        let narrow = full(&source, Some(rect(30, 5, 31, 65)), shade);
        assert_eq!(narrow[row + 30], u32::MAX);
        for x in [29, 31] {
            assert_eq!(narrow[row + x], base[row + x]);
        }
        let outside = full(&source, Some(rect(-5, 5, 50, 65)), shade);
        assert_eq!(outside[row - 1], base[row - 1]);
        assert_eq!(outside[row], if frozen { 0xff20_2020 } else { 0 });
        assert_eq!(outside[row + 49], u32::MAX);
    }
}

#[test]
fn selections_in_the_lower_half_of_a_portrait_display_are_drawn() {
    let (width, height) = (100, 300);
    let mut pixels = vec![0u32; (width * height) as usize];
    Shade {
        frozen: false,
        alpha: 128,
    }
    .paint(
        &mut pixels,
        width,
        Some(rect(20, 200, 80, 280)),
        rect(0, 0, width, height),
    );
    let at = |x: i32, y: i32| pixels[(y * width + x) as usize];
    assert_eq!(at(50, 240), 0);
    assert_eq!(at(20, 240), u32::MAX);
    assert_eq!(at(10, 240), 0x8000_0000);
}
