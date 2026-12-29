use std::io::{self, Read as _, Seek};
use std::path::Path;

const MAX_CURSOR_BYTES: u64 = 8 * 1024 * 1024;

pub(super) fn extract<R: io::Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    index: usize,
    destination: &Path,
) -> Result<(), String> {
    let mut entry = archive
        .by_index(index)
        .map_err(|error| format!("Failed extracting zip entry {index}: {error}"))?;
    let expected = entry.size();
    if expected == 0 || expected > MAX_CURSOR_BYTES {
        return Err("Extracted cursor file has an invalid size".to_string());
    }
    super::staging::write_file(destination, |output| {
        let copied = io::copy(&mut entry.by_ref().take(MAX_CURSOR_BYTES + 1), output)
            .map_err(|error| format!("Could not extract cursor file: {error}"))?;
        if copied != expected || copied > MAX_CURSOR_BYTES {
            return Err("Extracted cursor file has an invalid size".to_string());
        }
        Ok(())
    })
}

#[cfg(test)]
#[path = "zip_extraction_tests.rs"]
mod tests;
