// --- SCREEN CAPTURE ---
// GDI-based fast screen capture for screenshot overlays.

mod readback;
pub(crate) use readback::{capture_region, visible_region};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_GDIOBJECTS_PEAK, GR_USEROBJECTS, GR_USEROBJECTS_PEAK, GetCurrentProcess,
    GetGuiResources,
};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug)]
pub struct GuiResourcesSnapshot {
    pub gdi_objects: u32,
    pub user_objects: u32,
    pub gdi_peak: u32,
    pub user_peak: u32,
}

pub fn gui_resources_snapshot() -> GuiResourcesSnapshot {
    unsafe {
        let process = GetCurrentProcess();
        GuiResourcesSnapshot {
            gdi_objects: GetGuiResources(process, GR_GDIOBJECTS),
            user_objects: GetGuiResources(process, GR_USEROBJECTS),
            gdi_peak: GetGuiResources(process, GR_GDIOBJECTS_PEAK),
            user_peak: GetGuiResources(process, GR_USEROBJECTS_PEAK),
        }
    }
}

pub fn format_gui_resources(snapshot: GuiResourcesSnapshot) -> String {
    format!(
        "gdi={} user={} gdi_peak={} user_peak={}",
        snapshot.gdi_objects, snapshot.user_objects, snapshot.gdi_peak, snapshot.user_peak
    )
}

fn gdi_error(context: &str) -> anyhow::Error {
    let error_code = unsafe { windows::Win32::Foundation::GetLastError().0 };
    let error = windows::core::Error::from_thread();
    let resources = format_gui_resources(gui_resources_snapshot());
    anyhow::anyhow!(
        "GDI Error: {} (GetLastError={}, {}, {})",
        context,
        error_code,
        error,
        resources
    )
}

/// Wrapper for GDI Handle to ensure cleanup on drop.
pub struct GdiCapture {
    pub(crate) hbitmap: HBITMAP,
    pub(crate) origin: (i32, i32),
    pub width: i32,
    pub height: i32,
}

// SAFETY: an HBITMAP is a process-global GDI handle, so the owning value may
// move to another thread. It is deliberately not Sync: a bitmap can be selected
// into only one device context at a time, so two threads must never read the
// same capture through shared references concurrently.
unsafe impl Send for GdiCapture {}

impl Drop for GdiCapture {
    fn drop(&mut self) {
        unsafe {
            if !self.hbitmap.is_invalid() {
                let _ = DeleteObject(self.hbitmap.into());
            }
        }
    }
}

fn desktop_bounds() -> RECT {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        RECT {
            left,
            top,
            right: left.saturating_add(GetSystemMetrics(SM_CXVIRTUALSCREEN)),
            bottom: top.saturating_add(GetSystemMetrics(SM_CYVIRTUALSCREEN)),
        }
    }
}

/// Capture the entire virtual screen using GDI.
pub fn capture_screen_fast() -> anyhow::Result<GdiCapture> {
    unsafe {
        let bounds = desktop_bounds();
        let (x, y) = (bounds.left, bounds.top);
        let width = bounds.right - x;
        let height = bounds.bottom - y;
        if width <= 0 || height <= 0 {
            return Err(anyhow::anyhow!(
                "GDI Error: Invalid screen dimensions ({} x {})",
                width,
                height
            ));
        }

        let hdc_screen = crate::win_gdi::WindowDc::get(None)
            .ok_or_else(|| gdi_error("Failed to get screen device context"))?;
        let hdc_mem = crate::win_gdi::MemoryDc::create_compatible(Some(hdc_screen.raw()))
            .ok_or_else(|| gdi_error("Failed to create compatible device context"))?;
        let hbitmap = crate::win_gdi::OwnedGdiObject::from_raw(
            CreateCompatibleBitmap(hdc_screen.raw(), width, height).into(),
        )
        .ok_or_else(|| gdi_error("Failed to create compatible bitmap"))?;
        let selected = crate::win_gdi::SelectedObject::select(hdc_mem.raw(), hbitmap.raw())
            .ok_or_else(|| gdi_error("Failed to select compatible bitmap"))?;

        let blit_result = BitBlt(
            hdc_mem.raw(),
            0,
            0,
            width,
            height,
            Some(hdc_screen.raw()),
            x,
            y,
            SRCCOPY,
        );
        drop(selected);
        drop(hdc_mem);
        drop(hdc_screen);

        if let Err(err) = blit_result {
            drop(hbitmap);
            let resources = format_gui_resources(gui_resources_snapshot());
            return Err(anyhow::anyhow!(
                "GDI Error: Failed to copy screen into bitmap: {} ({})",
                err,
                resources
            ));
        }

        Ok(GdiCapture {
            hbitmap: HBITMAP(hbitmap.into_raw().0),
            origin: (x, y),
            width,
            height,
        })
    }
}

/// Publishes `capture` as the selection overlay's background while `show`
/// runs, then releases the full-virtual-screen bitmap on every exit path,
/// a panic included, so the user's screen pixels are never retained.
pub fn with_published_capture<R>(
    capture: GdiCapture,
    show: impl FnOnce() -> R,
) -> anyhow::Result<R> {
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            let mut app = crate::APP.lock().unwrap_or_else(|error| error.into_inner());
            app.screenshot_handle = None;
        }
    }
    crate::APP
        .lock()
        .map_err(|_| anyhow::anyhow!("settings unavailable"))?
        .screenshot_handle = Some(capture);
    let _release = Release;
    Ok(show())
}

#[cfg(test)]
mod tests;
