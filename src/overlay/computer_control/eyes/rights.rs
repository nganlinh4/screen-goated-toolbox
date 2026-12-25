//! Which windows run with more rights than this app.
//!
//! Windows drops mouse and keyboard input sent to such a window and still
//! reports it as delivered, so this has to be known before acting.

use anyhow::{Context, Result};
use std::os::windows::io::AsRawHandle;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

use crate::win_raii::own_handle;

/// Whether input sent to `window` would be lost.
pub(super) fn out_of_reach(window: HWND) -> bool {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    if process == 0 || process == std::process::id() {
        return false;
    }
    let Ok(ours) = level(unsafe { GetCurrentProcess() }) else {
        return false;
    };
    let opened = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) };
    let Some(theirs) = opened.ok().and_then(|handle| unsafe { own_handle(handle) }) else {
        return false;
    };
    // An administrator's program does not even let us ask.
    level(HANDLE(theirs.as_raw_handle())).map_or(true, |level| level > ours)
}

/// The mandatory level: 0x1000 low, 0x2000 normal, 0x3000 administrator.
fn level(process: HANDLE) -> Result<u32> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
        let _token = own_handle(token).context("no token")?;
        // Aligned for the label; its SID follows it in the same buffer.
        let mut label = [0_u64; 16];
        let mut written = 0;
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(label.as_mut_ptr().cast()),
            size_of_val(&label) as u32,
            &mut written,
        )?;
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).saturating_sub(1);
        Ok(*GetSidSubAuthority(sid, last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

    #[test]
    fn our_own_level_is_known_and_the_desktop_is_judged_without_failing() {
        let ours = level(unsafe { GetCurrentProcess() }).unwrap();
        assert!((0x1000..=0x4000).contains(&ours), "{ours:#x}");
        out_of_reach(unsafe { GetDesktopWindow() });
        assert!(!out_of_reach(HWND::default()));
    }
}
