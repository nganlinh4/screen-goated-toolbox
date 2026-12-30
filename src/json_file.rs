//! Stream open-ended histories in blocks. Parse small, capped documents from a
//! slice so large strings can be read directly from the input buffer.

use serde::de::DeserializeOwned;
use std::io::{self, BufReader, Read};

pub(crate) fn read<T: DeserializeOwned>(source: impl Read) -> io::Result<T> {
    serde_json::from_reader(BufReader::new(source))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(crate) fn read_bounded<T: DeserializeOwned>(
    source: impl Read,
    size_hint: u64,
    limit: u64,
) -> io::Result<T> {
    // Metadata is a hint. Cap the actual read and probe one additional byte
    // so even trailing whitespace counts if the file grew after inspection.
    let mut bytes = Vec::with_capacity((size_hint.min(limit) as usize).saturating_add(1));
    source
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "JSON file exceeds its size limit",
        ));
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Counted {
        source: Cursor<Vec<u8>>,
        calls: usize,
    }

    impl Read for Counted {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            self.source.read(buf)
        }
    }

    #[test]
    fn large_values_are_read_in_blocks_without_changing_escapes_or_unicode() {
        let expected = vec!["ab🔍\n\"".repeat(8192)];
        let bytes = serde_json::to_vec(&expected).unwrap();
        let mut file = Counted {
            source: Cursor::new(bytes),
            calls: 0,
        };
        let loaded: Vec<String> = read(&mut file).unwrap();
        assert_eq!(loaded, expected);
        assert!(file.calls < 100, "unexpected read calls: {}", file.calls);
    }

    #[test]
    fn byte_limit_caps_read_ahead_and_includes_trailing_whitespace() {
        let mut bytes = Cursor::new(b"[42]    extra");
        assert_eq!(
            read_bounded::<Vec<u8>>(&mut bytes, 2, 4)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(bytes.position(), 5);
        assert_eq!(
            read_bounded::<Vec<u8>>(&b"[42]"[..], u64::MAX, 4).unwrap(),
            [42]
        );
        assert!(read_bounded::<Vec<u8>>(&b"[42]"[..], 3, 3).is_err());
        assert!(read_bounded::<Vec<u8>>(&b"[42]x"[..], 5, 5).is_err());
        assert!(read_bounded::<Vec<u8>>(&b"[42"[..], 4, 4).is_err());
        assert_eq!(read_bounded::<Vec<u8>>(&b"[42] "[..], 1, 5).unwrap(), [42]);
        assert!(read::<Vec<u8>>(&b"[42]x"[..]).is_err());
        assert!(read::<Vec<u8>>(&b"[42"[..]).is_err());
    }
}
