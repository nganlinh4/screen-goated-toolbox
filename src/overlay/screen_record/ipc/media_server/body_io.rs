use std::io::Write as _;
use std::path::Path;

use tiny_http::Request;

use crate::overlay::screen_record::owned_file::OwnedFile;

pub(super) const MAX_RESTORED_VIDEO_BYTES: u64 = 32 * 1024 * 1024 * 1024;
pub(super) const MAX_IMPORTED_VIDEO_BYTES: u64 = 32 * 1024 * 1024 * 1024;
pub(super) const MAX_IMPORTED_AUDIO_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ExpectedBodyLength {
    Exact(u64),
    Chunked,
}

/// Captures and validates the declared upload framing before any output file is
/// created or `request.as_reader()` is borrowed.
pub(super) fn expected_body_length(
    request: &Request,
    max_bytes: u64,
) -> Result<ExpectedBodyLength, String> {
    if let Some(declared) = request.body_length() {
        let declared = declared as u64;
        if declared == 0 {
            return Err("Upload is empty".to_string());
        }
        if declared > max_bytes {
            return Err(format!("Upload exceeds the {max_bytes}-byte limit"));
        }
        return Ok(ExpectedBodyLength::Exact(declared));
    }
    let is_chunked = request.headers().iter().any(|header| {
        header.field.equiv("Transfer-Encoding")
            && header
                .value
                .as_str()
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("chunked"))
    });
    if is_chunked {
        Ok(ExpectedBodyLength::Chunked)
    } else {
        Err("Upload is missing Content-Length".to_string())
    }
}

/// Streams a request body into an exclusively created staging file, enforcing
/// both `max_bytes` and exact declared length (so premature HTTP EOFs are
/// rejected and never leave partial files behind).
pub(super) fn write_body_bounded(
    reader: &mut dyn std::io::Read,
    output: &Path,
    expected: ExpectedBodyLength,
    max_bytes: u64,
) -> Result<(OwnedFile, u64), String> {
    if let ExpectedBodyLength::Exact(declared) = expected {
        if declared == 0 {
            return Err("Upload is empty".to_string());
        }
        if declared > max_bytes {
            return Err(format!("Upload exceeds the {max_bytes}-byte limit"));
        }
    }
    let (owned, mut file) =
        OwnedFile::create_new(output).map_err(|error| format!("Create upload file: {error}"))?;
    let mut total = 0u64;
    let mut buffer = [0u8; 1024 * 1024];
    loop {
        let count = reader
            .read(&mut buffer)
            .map_err(|error| format!("Read upload body: {error}"))?;
        if count == 0 {
            break;
        }
        total = total
            .checked_add(count as u64)
            .ok_or_else(|| "Upload byte count overflowed".to_string())?;
        if total > max_bytes {
            return Err(format!("Upload exceeds the {max_bytes}-byte limit"));
        }
        if let ExpectedBodyLength::Exact(declared) = expected
            && total > declared
        {
            return Err(format!(
                "Upload exceeded declared length ({total} > {declared} bytes)"
            ));
        }
        file.write_all(&buffer[..count])
            .map_err(|error| format!("Write upload file: {error}"))?;
    }
    if total == 0 {
        return Err("Upload is empty".to_string());
    }
    if let ExpectedBodyLength::Exact(declared) = expected
        && total != declared
    {
        return Err(format!(
            "Upload ended early: received {total} of {declared} bytes"
        ));
    }
    file.sync_all()
        .map_err(|error| format!("Sync upload file: {error}"))?;
    drop(file);
    Ok((owned, total))
}

#[cfg(test)]
mod tests {
    use super::{ExpectedBodyLength, write_body_bounded};

    fn unique_temp_path(label: &str) -> std::path::PathBuf {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).unwrap();
        crate::paths::test_scratch_dir().join(format!(
            "sgt-body-io-{label}-{}-{}",
            std::process::id(),
            u64::from_ne_bytes(random)
        ))
    }

    #[test]
    fn bounded_writer_rejects_one_byte_over_limit_and_removes_the_file() {
        let path = unique_temp_path("limit");
        assert!(
            write_body_bounded(&mut &b"1234"[..], &path, ExpectedBodyLength::Chunked, 3).is_err()
        );
        assert!(!path.exists());
        let (owned, bytes) =
            write_body_bounded(&mut &b"123"[..], &path, ExpectedBodyLength::Exact(3), 3).unwrap();
        assert_eq!(bytes, 3);
        drop(owned);
        assert!(!path.exists());
    }

    #[test]
    fn declared_length_over_limit_fails_without_creating_a_file() {
        let path = unique_temp_path("declared-over");
        assert!(
            write_body_bounded(&mut &b"abc"[..], &path, ExpectedBodyLength::Exact(100), 16)
                .is_err()
        );
        assert!(!path.exists());
    }

    #[test]
    fn premature_eof_before_declared_length_is_rejected_and_cleaned_up() {
        let path = unique_temp_path("truncated");
        let error = write_body_bounded(
            &mut &b"partial"[..],
            &path,
            ExpectedBodyLength::Exact(1_000_000),
            2_000_000,
        )
        .err()
        .unwrap();
        assert!(error.contains("ended early"), "{error}");
        assert!(
            !path.exists(),
            "truncated upload must be deleted and never published"
        );
    }
}
