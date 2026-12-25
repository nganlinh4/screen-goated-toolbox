//! What a command writes, collected while it runs and made readable.

use std::io::Read;
use std::sync::{Arc, Mutex};

use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

use crate::win_raii::lock_unpoisoned;

/// Windows PowerShell packs its messages in XML when nobody reads along.
const PACKED: &str = "#< CLIXML";

#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    was_cut: bool,
    is_over: bool,
}

/// One pipe of a command. It is read to its end on a thread of its own, also
/// after the command was answered: a program that is still running would stand
/// still once the pipe is full.
#[derive(Default)]
pub(super) struct Output(Arc<Mutex<Kept>>);

impl Output {
    pub(super) fn of<R: Read + Send + 'static>(pipe: Option<R>, most_bytes: usize) -> Self {
        let output = Self::default();
        let Some(mut pipe) = pipe else {
            lock_unpoisoned(&output.0).is_over = true;
            return output;
        };
        let kept = Arc::clone(&output.0);
        std::thread::spawn(move || {
            let mut piece = [0_u8; 4096];
            loop {
                let count = pipe.read(&mut piece).unwrap_or(0);
                let mut kept = lock_unpoisoned(&kept);
                if count == 0 {
                    kept.is_over = true;
                    return;
                }
                let room = most_bytes.saturating_sub(kept.bytes.len());
                kept.bytes.extend_from_slice(&piece[..count.min(room)]);
                kept.was_cut |= count > room;
            }
        });
        output
    }

    /// Whether every program that could write into it is gone.
    pub(super) fn is_over(&self) -> bool {
        lock_unpoisoned(&self.0).is_over
    }

    /// The text so far, and whether there was more than was kept.
    pub(super) fn so_far(&self) -> (String, bool) {
        let kept = lock_unpoisoned(&self.0);
        let text = unpacked(&decoded(&kept.bytes));
        (text.trim_end().to_string(), kept.was_cut)
    }
}

/// Programs write UTF-8, UTF-16 or the code page of the console, and none of
/// them says which.
fn decoded(bytes: &[u8]) -> String {
    if is_utf16(bytes) {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect();
        return String::from_utf16_lossy(&units)
            .trim_start_matches('\u{feff}')
            .to_string();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        // Cut in the middle of a character.
        Err(error) if error.error_len().is_none() => {
            String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned()
        }
        Err(_) => from_console(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into()),
    }
}

/// Latin letters have an empty second byte there, which no other text has.
fn is_utf16(bytes: &[u8]) -> bool {
    let units = bytes.as_chunks::<2>().0;
    let latin = units.iter().filter(|unit| unit[0] != 0 && unit[1] == 0);
    bytes.starts_with(&[0xff, 0xfe]) || (!units.is_empty() && latin.count() * 2 > units.len())
}

fn from_console(bytes: &[u8]) -> Option<String> {
    let convert = |into: Option<&mut [u16]>| {
        let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS::default();
        let count = unsafe { MultiByteToWideChar(CP_OEMCP, flags, bytes, into) };
        usize::try_from(count).ok().filter(|count| *count > 0)
    };
    let mut units = vec![0_u16; convert(None)?];
    convert(Some(&mut units))?;
    Some(String::from_utf16_lossy(&units))
}

/// The messages in `text` as a person would have seen them. What programs
/// wrote between them stays as it is.
fn unpacked(text: &str) -> String {
    let Some((before, mut rest)) = text.split_once(PACKED) else {
        return text.to_string();
    };
    rest = rest.trim_start();
    let mut out = before.to_string();
    while let Some(start) = rest.find("<Objs ") {
        out.push_str(&rest[..start]);
        let (messages, after) = match rest[start..].split_once("</Objs>") {
            Some(parts) => parts,
            None => (&rest[start..], ""),
        };
        for message in messages.split("<S S=\"").skip(1) {
            let message = message.split_once("\">").map_or("", |(_, message)| message);
            let message = message.split("</S>").next().unwrap_or_default();
            out.push_str(unescaped(message).trim_end_matches(['\r', '\n']));
            out.push('\n');
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `_x000A_` stands for one unit of UTF-16.
fn unescaped(text: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("_x") {
        units.extend(rest[..start].encode_utf16());
        let code = rest.get(start + 2..start + 6);
        let unit = code.and_then(|code| u16::from_str_radix(code, 16).ok());
        let length = match unit {
            Some(unit) if rest[start + 6..].starts_with('_') => {
                units.push(unit);
                7
            }
            _ => {
                units.extend("_x".encode_utf16());
                2
            }
        };
        rest = &rest[start + length..];
    }
    units.extend(rest.encode_utf16());
    String::from_utf16_lossy(&units)
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_in_the_encoding_it_was_written_in() {
        assert_eq!(decoded("Größe 크기".as_bytes()), "Größe 크기");
        // Cut inside the last letter.
        assert_eq!(decoded(&"크기".as_bytes()[..5]), "크");
        let wide: Vec<u8> = "name\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decoded(&wide), "name\r\n");
        assert_eq!(decoded(b""), "");
        // Not UTF-8, so it is read as the console would show it.
        let shown = decoded(&[b'a', 0xb0, 0xa1, b'b']);
        assert!(shown.starts_with('a') && shown.ends_with('b'), "{shown}");
        assert!(!shown.contains('\u{fffd}'), "{shown}");
    }

    #[test]
    fn packed_messages_are_shown_as_text() {
        let packed = "first\r\n#< CLIXML\r\nsecond\r\n<Objs Version=\"1.1.0.1\" xmlns=\"x\">\
            <Obj S=\"progress\" RefId=\"0\"><MS><SD> </SD></MS></Obj>\
            <S S=\"Error\">1 &lt; 2 is_x0020_wrong_x000D__x000A_</S>\
            <S S=\"warning\">careful</S></Objs>last";
        assert_eq!(
            unpacked(packed),
            "first\r\nsecond\r\n1 < 2 is wrong\ncareful\nlast"
        );
        assert_eq!(unpacked("plain"), "plain");
        // Cut off before its end.
        let cut = "#< CLIXML\r\n<Objs a=\"b\"><S S=\"Error\">half";
        assert_eq!(unpacked(cut), "half\n");
        assert_eq!(
            unescaped("a_xb _x005F_x0041_ _x가나"),
            "a_xb _x0041_ _x가나"
        );
    }

    #[test]
    fn a_pipe_keeps_what_fits_and_is_read_to_its_end() {
        let output = Output::of(Some(std::io::repeat(b'a').take(10_000)), 100);
        while !output.is_over() {
            std::thread::yield_now();
        }
        assert_eq!(output.so_far(), ("a".repeat(100), true));
        assert!(Output::of(None::<std::io::Empty>, 1).is_over());
    }
}
