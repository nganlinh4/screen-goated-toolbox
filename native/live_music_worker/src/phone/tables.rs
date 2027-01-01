//! Reads the numbers of the models straight from their files.

use super::matrix::Matrix;
use anyhow::{Context, Result, bail};
use bytemuck::AnyBitPattern;
use memmap2::{Mmap, MmapOptions};
use serde::Deserialize;
use std::{collections::HashMap, fs::File, path::Path};

/// A `safetensors` file: a list of names and places, then the numbers.
/// `scripts/live_music_phone_models.py` writes them.
pub(super) struct Tables {
    numbers: &'static [u8],
    places: HashMap<String, Place>,
}

#[derive(Deserialize)]
struct Place {
    data_offsets: [usize; 2],
}

/// When the numbers come into memory.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    Now,
    WhenNeeded,
}

impl Tables {
    pub(super) fn open(path: &Path, reading: Reading) -> Result<Self> {
        Self::read(path, reading).with_context(|| format!("cannot read {}", path.display()))
    }

    fn read(path: &Path, reading: Reading) -> Result<Self> {
        let file = File::open(path)?;
        let mut options = MmapOptions::new();
        if reading == Reading::Now {
            options.populate();
        }
        // SAFETY: nothing changes the files of an installed pack while they are used.
        let map: Mmap = unsafe { options.map(&file) }?;
        // The music plays until the process ends, and so long its numbers are needed.
        let bytes: &'static Mmap = Box::leak(Box::new(map));
        let (length, rest) = bytes.split_first_chunk().context("the file is empty")?;
        let length = usize::try_from(u64::from_le_bytes(*length))?;
        let (list, numbers) = rest
            .split_at_checked(length)
            .context("the list is cut off")?;
        let places: HashMap<String, Place> = serde_json::from_slice(list)?;
        for (name, Place { data_offsets }) in &places {
            let [start, end] = *data_offsets;
            if start > end || end > numbers.len() {
                bail!("{name} is cut off");
            }
        }
        Ok(Self { numbers, places })
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.places.contains_key(name)
    }

    pub(super) fn get<T: AnyBitPattern>(&self, name: &str) -> Result<&'static [T]> {
        let Place { data_offsets } = self
            .places
            .get(name)
            .with_context(|| format!("the music model lacks {name}"))?;
        let [start, end] = *data_offsets;
        match bytemuck::try_cast_slice(&self.numbers[start..end]) {
            Ok(numbers) => Ok(numbers),
            Err(error) => bail!("{name} has another shape: {error}"),
        }
    }

    /// The same for a table whose size is known.
    pub(super) fn sized<T: AnyBitPattern>(&self, name: &str, size: usize) -> Result<&'static [T]> {
        let numbers = self.get(name)?;
        if numbers.len() != size {
            bail!("{name} has {} numbers instead of {size}", numbers.len());
        }
        Ok(numbers)
    }

    pub(super) fn matrix(&self, name: &str, inputs: usize, outputs: usize) -> Result<Matrix> {
        Matrix::new(self, name, inputs, outputs)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::{io::Write as _, sync::atomic::AtomicU32};

    /// A file with these tables, each given as bytes.
    pub(in crate::phone) fn file(tables: &[(&str, &[u8])]) -> Tables {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("sgt-live-music-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut end = 0;
        let list: serde_json::Map<_, _> = tables
            .iter()
            .map(|(name, bytes)| {
                let start = end;
                end += bytes.len();
                let place = serde_json::json!({ "data_offsets": [start, end] });
                ((*name).to_owned(), place)
            })
            .collect();
        let mut list = serde_json::to_vec(&list).unwrap();
        list.resize((list.len() + 8).next_multiple_of(64) - 8, b' ');
        let mut file = File::create(&path).unwrap();
        file.write_all(&(list.len() as u64).to_le_bytes()).unwrap();
        file.write_all(&list).unwrap();
        for (_, bytes) in tables {
            file.write_all(bytes).unwrap();
        }
        drop(file);
        Tables::open(&path, Reading::WhenNeeded).unwrap()
    }

    #[test]
    fn numbers_are_found_by_name_and_checked_for_size() {
        let numbers = [1.5_f32, -2.0];
        let tables = file(&[("a", bytemuck::cast_slice(&numbers)), ("b", &[7; 4])]);
        assert_eq!(tables.sized::<f32>("a", 2).unwrap(), numbers);
        assert_eq!(tables.get::<u8>("b").unwrap(), [7; 4]);
        assert!(tables.sized::<f32>("a", 3).is_err());
        assert!(tables.get::<f32>("c").is_err());
    }
}
