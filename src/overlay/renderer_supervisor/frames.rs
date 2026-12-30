//! Newline-delimited renderer messages. Keep ordinary traffic in one reusable
//! buffer and release unusually large frames before blocking for more input.
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io::{self, BufRead, Read, Write};
use std::sync::{LazyLock, Mutex};

const RETAIN_BYTES: usize = 16 * 1024;

#[derive(Default)]
pub(crate) struct Frame {
    bytes: Vec<u8>,
}

impl Frame {
    /// Includes the newline in both the byte limit and the returned payload.
    pub(crate) fn read(
        &mut self,
        input: &mut dyn BufRead,
        limit: usize,
    ) -> io::Result<Option<&[u8]>> {
        if self.bytes.capacity() > RETAIN_BYTES {
            self.bytes = Vec::new();
        } else {
            self.bytes.clear();
        }
        let read = input
            .take(limit.saturating_add(1) as u64)
            .read_until(b'\n', &mut self.bytes)?;
        if read > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "renderer event exceeded size limit",
            ));
        }
        Ok((read != 0).then_some(&self.bytes))
    }

    /// Match BufRead::lines().map_while(Result::ok) on UTF-8, EOF and CRLF.
    pub(crate) fn line(&mut self, input: &mut dyn BufRead) -> Option<&str> {
        let bytes = self.read(input, usize::MAX).ok()??;
        let text = std::str::from_utf8(bytes).ok()?;
        Some(match text.strip_suffix('\n') {
            Some(s) => s.strip_suffix('\r').unwrap_or(s),
            None => text,
        })
    }
}

pub(crate) fn commands<C: DeserializeOwned>() -> impl Iterator<Item = C> {
    let mut input = io::stdin().lock();
    let mut frame = Frame::default();
    std::iter::from_fn(move || {
        loop {
            let line = frame.line(&mut input)?;
            if let Ok(command) = serde_json::from_str(line) {
                return Some(command);
            }
        }
    })
}

/// Pipe writes and in-memory scripts use the same serializer for each protocol.
pub(crate) fn encode(output: &mut dyn Write, value: &impl Serialize) -> serde_json::Result<()> {
    serde_json::to_writer(output, value)
}

/// Both pages install their own handler for these private command frames.
pub(crate) fn append_command(
    script: &mut Vec<u8>,
    command: &impl Serialize,
) -> serde_json::Result<()> {
    script.extend_from_slice(b"window.applyHostFrame(");
    encode(script, command)?;
    script.extend_from_slice(b");");
    Ok(())
}

pub(crate) fn write_to(output: &mut dyn Write, value: &impl Serialize) -> anyhow::Result<()> {
    encode(output, value)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

fn event_output() -> io::BufWriter<io::Stdout> {
    // Coalesce the small pieces of ordinary acknowledgements. Large string
    // fields bypass this buffer and go directly to the pipe.
    io::BufWriter::with_capacity(256, io::stdout())
}

pub(crate) fn emit(event: &impl Serialize) -> anyhow::Result<()> {
    // Startup diagnostics may share the pipe with a background writer. Hold
    // the lock for one complete frame, never across a receive.
    static OUTPUT: LazyLock<Mutex<io::BufWriter<io::Stdout>>> =
        LazyLock::new(|| Mutex::new(event_output()));
    let mut output = OUTPUT.lock().unwrap();
    let result = write_to(&mut *output, event);
    if result.is_err() {
        // Do not retry a partially serialized event on the next flush.
        let _ = std::mem::replace(&mut *output, event_output()).into_parts();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_lines_keep_utf8_and_original_line_endings() {
        for bytes in [
            &b"first\r\n\nlast\r"[..],
            "é\n文字\n".as_bytes(),
            &b"start\n\xff\ntrailing"[..],
            &b""[..],
        ] {
            let mut input = io::BufReader::with_capacity(2, bytes);
            let mut frame = Frame::default();
            for expected in bytes.lines().map_while(Result::ok) {
                assert_eq!(frame.line(&mut input), Some(expected.as_str()));
            }
            assert_eq!(frame.line(&mut input), None);
        }
    }

    #[test]
    fn common_frames_reuse_storage_but_large_ones_retire_before_idle() {
        let mut frame = Frame::default();
        let mut input = &b"first\nnext\n"[..];
        assert_eq!(frame.line(&mut input), Some("first"));
        let start = frame.bytes.as_ptr();
        assert_eq!(frame.line(&mut input), Some("next"));
        assert_eq!(frame.bytes.as_ptr(), start);
        let big = vec![b'a'; RETAIN_BYTES * 2];
        let mut input = big.as_slice();
        assert_eq!(
            frame.read(&mut input, big.len()).unwrap(),
            Some(big.as_slice())
        );
        assert!(frame.read(&mut input, big.len()).unwrap().is_none());
        assert_eq!(frame.bytes.capacity(), 0);
    }

    #[test]
    fn written_frames_round_trip_and_propagate_output_errors() {
        let mut output = Vec::new();
        let text = "multiple\nlines and \u{2028} Unicode";
        write_to(&mut output, &text).unwrap();
        write_to(&mut output, &73).unwrap();
        let mut input = output.as_slice();
        let mut frame = Frame::default();
        assert_eq!(
            frame.line(&mut input).unwrap(),
            serde_json::to_string(text).unwrap()
        );
        assert_eq!(frame.line(&mut input), Some("73"));
        assert_eq!(frame.line(&mut input), None);
        let mut short = [0u8; 4];
        assert!(write_to(&mut short.as_mut_slice(), &text).is_err());
        assert!(write_to(&mut short.as_mut_slice(), &1234).is_err());
    }
}
