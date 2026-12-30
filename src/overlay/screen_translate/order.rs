//! Stable ordering for screen regions. Rank each item once, then sort
//! (rank, original index) pairs instead of moving text and geometry while
//! comparing. The common small batches need no heap allocation.

type Entry = (u64, usize);

pub(super) fn by_axes<T>(values: &mut [T], key: impl Fn(&T) -> (u32, u32)) {
    by_rank(values, |v| {
        let (primary, secondary) = key(v);
        (u64::from(primary) << 32) | u64::from(secondary)
    })
}

pub(super) fn by_rank<T>(values: &mut [T], key: impl Fn(&T) -> u64) {
    if values.len() < 2 {
        return;
    }
    let mut small = [(0, 0); 32];
    let mut storage;
    let entries = if values.len() <= small.len() {
        &mut small[..values.len()]
    } else {
        storage = vec![(0, 0); values.len()];
        &mut storage[..]
    };
    for (index, (entry, value)) in entries.iter_mut().zip(values.iter()).enumerate() {
        *entry = (key(value), index);
    }
    arrange(entries, &mut |a, b| values.swap(a, b));
}

fn arrange(entries: &mut [Entry], swap: &mut dyn FnMut(usize, usize)) {
    entries.sort_unstable();
    // Each destination points to the source index it needs. Walk each
    // permutation cycle once, marking finished positions as identity.
    for start in 0..entries.len() {
        let mut pos = start;
        loop {
            let next = std::mem::replace(&mut entries[pos].1, pos);
            if next == start {
                break;
            }
            swap(pos, next);
            pos = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_small_order_matches_stable_sort_including_ties() {
        for len in 0..=7 {
            for mut value in 0..3_usize.pow(len) {
                let mut actual = (0..len)
                    .map(|index| {
                        let rank = value % 3;
                        value /= 3;
                        (rank as u64, index)
                    })
                    .collect::<Vec<_>>();
                let mut expected = actual.clone();
                expected.sort_by_key(|row| row.0);
                by_rank(&mut actual, |row| row.0);
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn coordinates_keep_all_bits_and_equal_rows_keep_source_order() {
        for len in [2, 31, 32, 33, 240, 4096] {
            let mut actual = (0..len)
                .map(|i| {
                    let x = [u32::MAX, 0, 3, 1, 0][i % 5];
                    let y = [0, u32::MAX, 42, 0, 1, 0, 31][i % 7];
                    ((x, y), i.to_string())
                })
                .collect::<Vec<_>>();
            let mut expected = actual.clone();
            expected.sort_by_key(|row| row.0);
            let calls = std::cell::Cell::new(0);
            by_axes(&mut actual, |row| {
                calls.set(calls.get() + 1);
                row.0
            });
            assert_eq!(calls.get(), len);
            assert_eq!(actual, expected);
        }
    }
}
