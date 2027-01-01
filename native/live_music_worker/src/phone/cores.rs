//! Decides which cores play. Phones have few strong cores and several small ones, in very
//! different mixes, so nothing here counts on certain numbers.

use super::composer;
use std::ops::Range;

/// A core at least this strong, compared with the best one, can play.
const STRONG: f32 = 0.5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Seats {
    /// The first one leads. No cores means that the system decides.
    pub composer: Vec<usize>,
    pub sound: Vec<usize>,
    /// Reads words beside the music.
    pub reader: Vec<usize>,
}

impl Seats {
    /// `strengths` has one number for each core, in the order of the cores.
    pub(super) fn among(strengths: &[u32]) -> Self {
        let best = strengths.iter().copied().max().unwrap_or(0);
        let even = strengths.iter().all(|&strength| strength == best);
        if even {
            return Self::default();
        }
        let mut cores: Vec<usize> = (0..strengths.len()).collect();
        cores.sort_by_key(|&core| (std::cmp::Reverse(strengths[core]), std::cmp::Reverse(core)));
        let strong = strengths
            .iter()
            .filter(|&&strength| strength as f32 >= STRONG * best as f32)
            .count();
        let Range { start, end } = Self::playing(strong);
        let (composer, sound) = cores[start..end].split_at((end - start - 1).min(composer::CORES));
        Self {
            composer: composer.to_vec(),
            sound: sound[..1].to_vec(),
            reader: cores[strong..].to_vec(),
        }
    }

    /// The strongest core draws the picture of the app, so it stays free where enough
    /// others are left.
    fn playing(strong: usize) -> Range<usize> {
        match strong {
            0..=2 => 0..2,
            3 => 0..3,
            _ => 1..4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seats(strengths: &[u32]) -> [Vec<usize>; 3] {
        let Seats {
            composer,
            sound,
            reader,
        } = Seats::among(strengths);
        [composer, sound, reader]
    }

    #[test]
    fn the_strongest_core_stays_free_where_three_others_can_play() {
        // Pixel 9: 4 small, 3 middle, 1 large.
        let pixel = [176, 176, 176, 176, 764, 764, 764, 1024];
        assert_eq!(seats(&pixel), [vec![6, 5], vec![4], vec![3, 2, 1, 0]]);
        // 2 small, 3 and 2 middle ones of two kinds, 1 large.
        let mixed = [325, 325, 825, 825, 825, 830, 830, 1024];
        assert_eq!(seats(&mixed), [vec![6, 5], vec![4], vec![1, 0]]);
        // 6 middle, 2 large.
        let large = [800, 800, 800, 800, 800, 800, 1024, 1024];
        assert_eq!(seats(&large), [vec![6, 5], vec![4], vec![]]);
    }

    #[test]
    fn phones_with_few_strong_cores_use_them_all() {
        let three = [300, 300, 300, 300, 300, 800, 800, 1024];
        assert_eq!(seats(&three), [vec![7, 6], vec![5], vec![4, 3, 2, 1, 0]]);
        let two = [300, 300, 300, 300, 300, 300, 1024, 1024];
        assert_eq!(seats(&two), [vec![7], vec![6], vec![5, 4, 3, 2, 1, 0]]);
    }

    #[test]
    fn the_system_decides_where_all_cores_are_alike() {
        assert_eq!(Seats::among(&[500; 8]), Seats::default());
        assert_eq!(Seats::among(&[]), Seats::default());
    }

    #[test]
    fn a_single_strong_core_gets_help() {
        let one = [300, 300, 300, 1024];
        assert_eq!(seats(&one), [vec![3], vec![2], vec![2, 1, 0]]);
    }
}
