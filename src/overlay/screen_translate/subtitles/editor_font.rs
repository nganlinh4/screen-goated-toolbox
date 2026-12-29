//! Reuse the shell's verified product font without requiring a system installation,
//! falling back to Windows Segoe UI until the font pack finishes downloading.
use anyhow::{Result, ensure};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{Win32::Graphics::Gdi::*, core::w};

pub(super) fn create(scale: f32) -> Result<HFONT> {
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    let mut registered = REGISTERED.load(Ordering::Acquire);
    if !registered && let Some(data) = crate::ui_assets::shell_font_bytes() {
        let ok = unsafe {
            let mut count = 0;
            // Windows copies font bytes into GDI memory and retains the private face until process exit.
            let handle = AddFontMemResourceEx(
                data.as_ptr().cast(),
                data.len() as u32,
                None,
                &raw mut count,
            );
            !handle.is_invalid() && count > 0
        };
        if ok {
            REGISTERED.store(true, Ordering::Release);
            registered = true;
        }
    }
    let face = if registered {
        w!("Google Sans Flex")
    } else {
        w!("Segoe UI")
    };
    let font = unsafe {
        CreateFontW(
            -(13.0 * scale).round() as i32,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            DEFAULT_PITCH.0 as u32,
            face,
        )
    };
    ensure!(!font.is_invalid(), "could not create the app's UI font");
    Ok(font)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_face_is_the_bundled_app_font() -> Result<()> {
        unsafe {
            let font = create(1.0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, font.into());
            let mut name = [0u16; 64];
            let count = GetTextFaceW(dc, Some(&mut name));
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            let _ = DeleteDC(dc);
            ensure!(count > 0, "font name missing");
            assert_eq!(
                String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap()]),
                "Google Sans Flex"
            );
        }
        Ok(())
    }
}
