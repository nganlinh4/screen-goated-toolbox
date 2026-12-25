//! Borrowing the clipboard: put a text there for one paste, then give the
//! user back what they had.

use super::*;

/// More than this is not copied; it would take too long.
const MOST_BYTES: usize = 64 * 1024 * 1024;
const ATTEMPTS: usize = 10;
const BETWEEN_ATTEMPTS: std::time::Duration = std::time::Duration::from_millis(15);

/// What was on the clipboard, as (format, bytes).
pub(crate) struct Kept(Vec<(u32, Vec<u8>)>);

/// Handles to drawings instead of memory. Windows makes a bitmap from the
/// memory format beside it.
const fn is_memory(format: u32) -> bool {
    const CF_BITMAP: u32 = 2;
    const CF_METAFILEPICT: u32 = 3;
    const CF_PALETTE: u32 = 9;
    const CF_ENHMETAFILE: u32 = 14;
    !matches!(
        format,
        CF_BITMAP | CF_METAFILEPICT | CF_PALETTE | CF_ENHMETAFILE | 0x80..=0x8E | 0x200..=0x3FF
    )
}

fn open(owner: &ClipboardOwner) -> anyhow::Result<crate::win_raii::ClipboardGuard> {
    crate::win_raii::ClipboardGuard::open_with_retry(Some(owner.hwnd), ATTEMPTS, BETWEEN_ATTEMPTS)
        .ok_or_else(|| anyhow::anyhow!("another program keeps the clipboard busy"))
}

/// Keep this publication out of Clipboard History and other devices.
fn mark_as_passing() {
    set_dword_format(w!("ExcludeClipboardContentFromMonitorProcessing"), 0);
    set_dword_format(w!("CanIncludeInClipboardHistory"), 0);
    set_dword_format(w!("CanUploadToCloudClipboard"), 0);
}

/// Put `text` on the clipboard and return what was there. Fails without
/// changing anything when that could not be given back.
pub(crate) fn lend_clipboard(text: &str) -> anyhow::Result<Kept> {
    let owner = ClipboardOwner::new(HWND::default())?;
    let _open = open(&owner)?;
    let kept = read_all()?;
    unsafe { EmptyClipboard() }?;
    let units: Vec<u8> = text
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_ne_bytes)
        .collect();
    let published = set_global_clipboard_data(CF_UNICODETEXT, &units);
    mark_as_passing();
    if !published {
        kept.publish();
        anyhow::bail!("the clipboard did not take the text");
    }
    Ok(kept)
}

impl Kept {
    pub(crate) fn give_back(self) -> anyhow::Result<()> {
        let owner = ClipboardOwner::new(HWND::default())?;
        let _open = open(&owner)?;
        unsafe { EmptyClipboard() }?;
        self.publish();
        Ok(())
    }

    fn publish(&self) {
        for (format, bytes) in &self.0 {
            set_global_clipboard_data(*format, bytes);
        }
        if !self.0.is_empty() {
            mark_as_passing();
        }
    }
}

fn read_all() -> anyhow::Result<Kept> {
    let mut kept = Vec::new();
    let (mut format, mut size, mut skipped) = (0, 0, false);
    loop {
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            break;
        }
        if !is_memory(format) {
            continue;
        }
        match read(format) {
            Some(bytes) => {
                size += bytes.len();
                anyhow::ensure!(size <= MOST_BYTES, "the clipboard holds too much");
                kept.push((format, bytes));
            }
            None => skipped = true,
        }
    }
    anyhow::ensure!(
        !(kept.is_empty() && skipped),
        "the clipboard holds something that cannot be kept"
    );
    Ok(Kept(kept))
}

fn read(format: u32) -> Option<Vec<u8>> {
    let handle = unsafe { GetClipboardData(format) }.ok()?;
    let lock = unsafe { crate::win_raii::GlobalLockGuard::lock(HGLOBAL(handle.0)) }?;
    let bytes = unsafe { std::slice::from_raw_parts(lock.as_ptr().cast::<u8>(), lock.len()) };
    (!bytes.is_empty()).then(|| bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawings_are_told_from_memory() {
        assert!(is_memory(CF_UNICODETEXT));
        assert!(is_memory(8), "a picture as memory");
        assert!(is_memory(0xC001), "formats of programs");
        assert!(!is_memory(2));
        assert!(!is_memory(14));
        assert!(!is_memory(0x300));
    }
}
