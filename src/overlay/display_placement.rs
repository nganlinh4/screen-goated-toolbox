//! Physical-pixel placement within the usable area of a Windows monitor.

#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY;
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::Graphics::Gdi::MonitorFromRect;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_FROM_FLAGS, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
};
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl WorkArea {
    fn from_rect(rect: RECT) -> Self {
        Self {
            x: rect.left,
            y: rect.top,
            width: (rect.right - rect.left).max(1),
            height: (rect.bottom - rect.top).max(1),
        }
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub fn center(self) -> POINT {
        POINT {
            x: self.x + self.width / 2,
            y: self.y + self.height / 2,
        }
    }

    pub fn centered(self, desired_width: i32, desired_height: i32) -> RECT {
        let width = desired_width.clamp(1, self.width);
        let height = desired_height.clamp(1, self.height);
        RECT {
            left: self.x + (self.width - width) / 2,
            top: self.y + (self.height - height) / 2,
            right: self.x + (self.width + width) / 2,
            bottom: self.y + (self.height + height) / 2,
        }
    }

    pub fn fit(self, x: i32, y: i32, desired_width: i32, desired_height: i32) -> RECT {
        let width = desired_width.clamp(1, self.width);
        let height = desired_height.clamp(1, self.height);
        let left = x.clamp(self.x, self.x + self.width - width);
        let top = y.clamp(self.y, self.y + self.height - height);
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    /// Physical size of a window authored in CSS pixels at `scale`, kept inside
    /// this work area. Stays in `f64` so 125% and 150% are not truncated.
    pub fn physical_size(self, css_width: f64, css_height: f64, scale: f64) -> (i32, i32) {
        let width = (css_width * scale).round() as i32;
        let height = (css_height * scale).round() as i32;
        (width.clamp(1, self.width), height.clamp(1, self.height))
    }

    /// Physical size for an app window: a share of this work area, kept between
    /// two CSS sizes so that the limits mean the same at every display scaling.
    #[cfg(not(feature = "recorder-worker"))]
    pub fn window_size(
        self,
        share: (f64, f64),
        css_min: (f64, f64),
        css_max: (f64, f64),
        scale: f64,
    ) -> (i32, i32) {
        self.physical_size(
            (f64::from(self.width) / scale * share.0).clamp(css_min.0, css_max.0),
            (f64::from(self.height) / scale * share.1).clamp(css_min.1, css_max.1),
            scale,
        )
    }

    #[cfg(not(feature = "recorder-worker"))]
    pub fn near_point(
        self,
        point: POINT,
        offset_x: i32,
        offset_y: i32,
        width: i32,
        height: i32,
    ) -> RECT {
        let x = point.x + offset_x;
        let y = point.y + offset_y;
        let x = if x + width > self.x + self.width {
            point.x - width - offset_x.abs()
        } else {
            x
        };
        let y = if y + height > self.y + self.height {
            point.y - height - offset_y.abs()
        } else {
            y
        };
        self.fit(x, y, width, height)
    }
}

pub(crate) fn primary_work_area() -> WorkArea {
    monitor_work_area(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn work_area_at_point(point: POINT) -> WorkArea {
    monitor_work_area(point, MONITOR_DEFAULTTONEAREST)
}

#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn fit_rect_to_work_area(rect: RECT) -> RECT {
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    area_for_monitor(monitor).fit(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    )
}

pub(crate) fn cursor_work_area() -> (POINT, WorkArea) {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    let area = monitor_work_area(point, MONITOR_DEFAULTTONEAREST);
    (point, area)
}

/// Applies the rectangle Windows suggests in `WM_DPICHANGED`, kept inside the
/// destination work area, so a window keeps its CSS size across monitors.
///
/// # Safety
/// `lparam` must be the `WM_DPICHANGED` parameter, which points at a `RECT`.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) unsafe fn apply_suggested_dpi_rect(hwnd: HWND, lparam: LPARAM) {
    let suggested = unsafe { *(lparam.0 as *const RECT) };
    let rect = fit_rect_to_work_area(suggested);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub(crate) fn window_work_area(hwnd: HWND) -> WorkArea {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    area_for_monitor(monitor)
}

/// Where notices stack up: centred above the bottom of the primary display.
pub(crate) fn notice_rect() -> RECT {
    notice_rect_in(primary_work_area(), primary_scale())
}

fn notice_rect_in(area: WorkArea, scale: f64) -> RECT {
    let (width, height) = area.physical_size(1200.0, 400.0, scale);
    let bottom_margin = (100.0 * scale).round() as i32;
    area.fit(
        area.x + (area.width - width) / 2,
        area.y + area.height - height - bottom_margin,
        width,
        height,
    )
}

pub(crate) fn primary_scale() -> f64 {
    monitor_scale(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) })
}

/// Scaling of the display a window is on.
pub(crate) fn window_scale(hwnd: HWND) -> f64 {
    monitor_scale(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
}

pub(crate) fn scale_at_point(point: POINT) -> f64 {
    monitor_scale(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) })
}

fn monitor_scale(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> f64 {
    let mut x = 96;
    let mut y = 96;
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_ok() {
        (f64::from(x) / 96.0).max(1.0)
    } else {
        1.0
    }
}

fn monitor_work_area(point: POINT, fallback: MONITOR_FROM_FLAGS) -> WorkArea {
    area_for_monitor(unsafe { MonitorFromPoint(point, fallback) })
}

fn area_for_monitor(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> WorkArea {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            WorkArea::from_rect(info.rcWork)
        } else {
            WorkArea {
                x: 0,
                y: 0,
                width: GetSystemMetrics(SM_CXSCREEN).max(1),
                height: GetSystemMetrics(SM_CYSCREEN).max(1),
            }
        }
    }
}

#[cfg(all(test, not(feature = "recorder-worker")))]
mod tests {
    use super::*;

    #[test]
    fn placement_stays_in_negative_origin_and_small_work_areas() {
        let area = WorkArea {
            x: -1366,
            y: -120,
            width: 1366,
            height: 680,
        };
        assert_eq!(
            area.centered(1600, 900),
            RECT {
                left: -1366,
                top: -120,
                right: 0,
                bottom: 560
            }
        );
        assert_eq!(
            area.fit(-2000, 900, 450, 70),
            RECT {
                left: -1366,
                top: 490,
                right: -916,
                bottom: 560
            }
        );
    }

    #[test]
    fn cursor_badge_flips_at_right_and_bottom_edges() {
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 1280,
            height: 680,
        };
        assert_eq!(
            area.near_point(POINT { x: 1260, y: 660 }, -20, 24, 240, 140),
            RECT {
                left: 1000,
                top: 496,
                right: 1240,
                bottom: 636
            }
        );
    }

    #[test]
    fn css_sizes_scale_with_the_target_monitor_without_truncation() {
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 3840,
            height: 2100,
        };
        assert_eq!(area.physical_size(560.0, 253.0, 2.0), (1120, 506));
        assert_eq!(area.physical_size(560.0, 253.0, 1.25), (700, 316));
        assert_eq!(area.physical_size(5000.0, 253.0, 1.5), (3840, 380));
    }

    #[test]
    fn saved_window_geometry_is_bounded_after_display_change() {
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 1920,
            height: 1020,
        };
        assert_eq!(
            area.fit(2400, 800, 2400, 1200),
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1020,
            }
        );
    }

    /// Full-HD to 8K, ultrawide, portrait, tablets, at the usual scalings.
    const DISPLAYS: [(i32, i32, f64); 10] = [
        (1280, 680, 1.0),
        (1366, 728, 1.0),
        (1920, 1032, 1.25),
        (1080, 1872, 1.0),
        (2560, 1032, 1.0),
        (3440, 1392, 1.0),
        (5120, 1392, 1.0),
        (2880, 1704, 2.0),
        (3840, 2088, 2.5),
        (7680, 4224, 3.0),
    ];

    #[test]
    fn app_windows_keep_a_readable_size_on_every_display() {
        for (width, height, scale) in DISPLAYS {
            let area = WorkArea {
                x: 0,
                y: 0,
                width,
                height,
            };
            let (w, h) = area.window_size((0.5, 0.55), (820.0, 540.0), (1100.0, 720.0), scale);
            let css = |physical: i32| f64::from(physical) / scale;
            let fits = |min: f64, whole: i32| min.min(css(whole)) - 1.0;
            assert!(css(w) >= fits(820.0, width) && css(w) <= 1101.0, "{w}");
            assert!(css(h) >= fits(540.0, height) && css(h) <= 721.0, "{h}");
        }
    }

    #[test]
    fn notices_stay_inside_and_centred_on_every_display() {
        for (width, height, scale) in DISPLAYS {
            let area = WorkArea {
                x: -width,
                y: 40,
                width,
                height,
            };
            let rect = notice_rect_in(area, scale);
            assert!(rect.left >= area.x && rect.right <= area.x + width);
            assert!(rect.top >= area.y && rect.bottom <= area.y + height);
            let slack = (rect.left - area.x) - (area.x + width - rect.right);
            assert!(slack.abs() <= 1, "{slack}");
        }
    }
}
