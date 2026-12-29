use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MAX_LISTING_BYTES: u64 = 1024 * 1024;
const MAX_CURSOR_BYTES: u64 = 8 * 1024 * 1024;
const PROCESS_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn list_entries(
    archive: &Path,
    stop_signal: &AtomicBool,
) -> Result<Vec<String>, String> {
    let mut child = hidden_command()
        .map_err(|error| format!("Could not resolve Windows archive reader: {error}"))?
        .arg("-tf")
        .arg(archive)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Could not start Windows archive reader: {error}"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Windows archive reader did not expose output".to_string())?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .by_ref()
            .take(MAX_LISTING_BYTES + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let status = wait_for_child(&mut child, stop_signal);
    let bytes = reader
        .join()
        .map_err(|_| "Windows archive listing reader panicked".to_string())?
        .map_err(|error| format!("Could not read archive listing: {error}"))?;
    status?;
    if bytes.len() as u64 > MAX_LISTING_BYTES {
        return Err("Archive listing is larger than allowed".to_string());
    }
    let listing = String::from_utf8(bytes)
        .map_err(|_| "Archive listing contains unsupported file names".to_string())?;
    Ok(listing
        .lines()
        .filter(|entry| !entry.trim().is_empty())
        .map(str::to_string)
        .collect())
}

pub(super) fn extract_entry(
    archive: &Path,
    entry: &str,
    destination: &Path,
    stop_signal: &AtomicBool,
) -> Result<(), String> {
    super::staging::write_file(destination, |output| {
        let mut child = hidden_command()
            .and_then(|mut command| {
                command
                    .arg("-xOf")
                    .arg(archive)
                    .arg("--")
                    .arg(entry)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
            })
            .map_err(|error| format!("Could not start Windows archive reader: {error}"))?;
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Windows archive reader did not expose file data".to_string());
        };
        let copied = std::thread::scope(|scope| {
            let writer = scope.spawn(move || -> std::io::Result<u64> {
                let bytes = std::io::copy(&mut stdout.by_ref().take(MAX_CURSOR_BYTES + 1), output)?;
                output.flush()?;
                output.sync_all()?;
                Ok(bytes)
            });
            let status = wait_for_child(&mut child, stop_signal);
            let result = writer.join();
            status?;
            result
                .map_err(|_| "Windows archive extraction reader panicked".to_string())?
                .map_err(|error| format!("Could not stage cursor file: {error}"))
        })?;
        if copied == 0 || copied > MAX_CURSOR_BYTES {
            return Err("Extracted cursor file has an invalid size".to_string());
        }
        Ok(())
    })
}

fn hidden_command() -> std::io::Result<Command> {
    use std::os::windows::process::CommandExt as _;
    let mut command = Command::new(crate::system_command::system_executable("tar.exe")?);
    command.creation_flags(0x0800_0000);
    Ok(command)
}

fn wait_for_child(child: &mut Child, stop_signal: &AtomicBool) -> Result<(), String> {
    let started = Instant::now();
    loop {
        if stop_signal.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cursor archive extraction was cancelled".to_string());
        }
        if started.elapsed() >= PROCESS_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cursor archive extraction timed out".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(format!("Windows archive reader failed with {status}"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "Could not wait for Windows archive reader: {error}"
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn lists_and_extracts_only_the_selected_entry() {
        let root = crate::paths::TestTempDir::new("bsdtar");
        let source = root.join("source");
        fs::create_dir_all(source.join("pack")).unwrap();
        fs::write(source.join("pack/Arrow.cur"), b"cursor-bytes").unwrap();
        fs::write(source.join("ignored.txt"), b"ignored").unwrap();
        let archive = root.join("fixture.tar");
        let status = hidden_command()
            .unwrap()
            .args(["-cf"])
            .arg(&archive)
            .arg("-C")
            .arg(&source)
            .arg(".")
            .status()
            .unwrap();
        assert!(status.success());

        let stop = AtomicBool::new(false);
        let entries = list_entries(&archive, &stop).unwrap();
        let selected = entries
            .iter()
            .find(|entry| entry.ends_with("pack/Arrow.cur"))
            .unwrap();
        let output = root.join("Arrow.cur");
        let unrelated = output.with_extension("tmp");
        fs::write(&unrelated, b"notes").unwrap();
        extract_entry(&archive, selected, &output, &stop).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"cursor-bytes");
        assert_eq!(fs::read(&unrelated).unwrap(), b"notes");
        fs::write(&output, b"edited").unwrap();
        assert!(extract_entry(&archive, selected, &output, &stop).is_err());
        assert_eq!(fs::read(&output).unwrap(), b"edited");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 4);
    }
}
