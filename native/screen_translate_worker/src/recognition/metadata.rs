//! Reads one text entry an ONNX file carries about itself, without loading the model.
//!
//! An ONNX file is a list of tagged fields. Entries are field 14, each holding its key as
//! field 1 and its value as field 2. Everything else, including the weights, is skipped.

use anyhow::{Context, Result, bail};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

const ENTRY: u64 = 14;
const KEY: u64 = 1;
const VALUE: u64 = 2;
const MAX_ENTRY: u64 = 4 * 1024 * 1024;

pub(super) fn entry(model: &Path, key: &str) -> Result<Option<String>> {
    find(BufReader::new(File::open(model)?), key)
        .with_context(|| format!("read the description of {}", model.display()))
}

fn find(mut file: impl Read + Seek, key: &str) -> Result<Option<String>> {
    while let Some((field, size)) = next(&mut file)? {
        if field != ENTRY {
            file.seek_relative(i64::try_from(size)?)?;
            continue;
        }
        if size > MAX_ENTRY {
            bail!("model description is too long");
        }
        let mut bytes = vec![0; usize::try_from(size)?];
        file.read_exact(&mut bytes)?;
        if let Some(value) = value(&bytes, key)? {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

fn value(entry: &[u8], key: &str) -> Result<Option<String>> {
    let (mut matches, mut value) = (false, None);
    let mut entry = std::io::Cursor::new(entry);
    while let Some((field, size)) = next(&mut entry)? {
        let start = usize::try_from(entry.position())?;
        let text = start
            .checked_add(usize::try_from(size)?)
            .and_then(|end| entry.get_ref().get(start..end))
            .context("model description is cut off")?;
        match field {
            KEY => matches = text == key.as_bytes(),
            VALUE => value = Some(std::str::from_utf8(text)?.to_owned()),
            _ => {}
        }
        entry.seek(SeekFrom::Current(i64::try_from(size)?))?;
    }
    Ok(value.filter(|_| matches))
}

/// The next field that has a length, and that length. Plain numbers are passed over.
fn next(file: &mut impl Read) -> Result<Option<(u64, u64)>> {
    while let Some(tag) = number(file)? {
        match tag & 7 {
            0 => drop(number(file)?.context("model file is cut off")?),
            1 => file.read_exact(&mut [0; 8])?,
            2 => {
                let size = number(file)?.context("model file is cut off")?;
                return Ok(Some((tag >> 3, size)));
            }
            5 => file.read_exact(&mut [0; 4])?,
            _ => bail!("not an ONNX model"),
        }
    }
    Ok(None)
}

/// Seven bits per byte, lowest first; the top bit says that more follow.
fn number(file: &mut impl Read) -> Result<Option<u64>> {
    let mut result = 0;
    for shift in (0..64).step_by(7) {
        let mut byte = [0];
        if file.read(&mut byte)? == 0 {
            if shift == 0 {
                return Ok(None);
            }
            bail!("model file is cut off");
        }
        result |= u64::from(byte[0] & 0x7F) << shift;
        if byte[0] & 0x80 == 0 {
            return Ok(Some(result));
        }
    }
    bail!("not an ONNX model")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
        let size = [(bytes.len() & 0x7F) as u8 | 0x80, (bytes.len() >> 7) as u8];
        [&[number << 3 | 2][..], &size, bytes].concat()
    }

    fn model() -> Vec<u8> {
        let entry = |key: &str, value: &str| {
            field(
                14,
                &[field(1, key.as_bytes()), field(2, value.as_bytes())].concat(),
            )
        };
        [
            vec![1 << 3, 0x88, 0x01],
            field(7, &[0xFF; 300]),
            entry("author", "x"),
            entry("character", "a\nă\n字"),
        ]
        .concat()
    }

    #[test]
    fn finds_an_entry_behind_the_weights() {
        let found = find(Cursor::new(model()), "character").unwrap();
        assert_eq!(found.as_deref(), Some("a\nă\n字"));
        assert_eq!(find(Cursor::new(model()), "charact").unwrap(), None);
    }

    #[test]
    fn broken_files_are_refused() {
        assert!(find(Cursor::new(&model()[..model().len() - 2]), "character").is_err());
        assert!(find(Cursor::new([0xFF; 32]), "character").is_err());
    }
}
