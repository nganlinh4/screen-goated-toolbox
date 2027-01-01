use sha2::{Digest as _, Sha256};

/// Lowercase hex, two digits per byte.
pub(crate) fn hex_lower(bytes: impl AsRef<[u8]>) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(DIGITS[usize::from(byte >> 4)].into());
        text.push(DIGITS[usize::from(byte & 15)].into());
    }
    text
}

pub(crate) fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    hex_lower(Sha256::digest(bytes))
}

/// Lowercase hex SHA-256 of everything `reader` yields, read in fixed chunks
/// so a multi-gigabyte file never has to fit in memory.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn sha256_reader(reader: &mut impl std::io::Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(crate::crypto::hex_lower(hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests {
    use super::sha256_reader;

    #[test]
    fn content_hash_matches_standard_empty_and_ascii_vectors() {
        for (content, hash) in [
            (
                "",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
        ] {
            assert_eq!(sha256_reader(&mut content.as_bytes()).unwrap(), hash);
        }
    }

    #[test]
    fn streamed_hash_spans_chunks_and_matches_the_in_memory_hash() {
        let bytes: Vec<u8> = (0..600_000_u32).map(|value| value as u8).collect();
        let streamed = sha256_reader(&mut bytes.as_slice()).unwrap();
        assert_eq!(streamed, crate::crypto::sha256_hex(&bytes));
    }
}
