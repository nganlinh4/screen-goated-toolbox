//! Pictures of one monitor, scaled down by the graphics driver while copying.

use std::ops::Range;

use anyhow::{Context, Result, anyhow, ensure};
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, EnumDisplayMonitors,
    GetMonitorInfoW, HALFTONE, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow, SRCCOPY, SetBrushOrgEx, SetStretchBltMode, StretchBlt,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow};
use windows::core::BOOL;

use super::pictures;
use crate::win_gdi::{MemoryDc, OwnedGdiObject, SelectedObject, WindowDc};

/// The model reads pictures at this short edge; larger ones only cost time.
const PICTURE_SHORT_EDGE: i32 = 768;
const JPEG_QUALITY: f32 = 0.8;
const GROUNDER_QUALITY: f32 = 0.88;
/// In pixels: small enough that an icon fills some of it.
const CLOSE_UP: (i32, i32) = (640, 360);
/// The small gray copy used to tell whether the screen still moves.
pub(super) const GLANCE: (i32, i32) = (128, 72);
/// In pixels of a fine look; a cursor has some 20.
const A_FEW_LETTERS: usize = 80;
const OTHER_COLOR: u8 = 24;
/// A cell of a glance that shows our own drawings.
pub(super) const UNSEEN: u8 = 255;

/// A rectangle in physical screen pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(in crate::overlay::computer_control) struct Area {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub(super) fn from_rect(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        }
    }

    pub(in crate::overlay::computer_control) fn center(self) -> (i32, i32) {
        (self.left + self.width / 2, self.top + self.height / 2)
    }

    pub(in crate::overlay::computer_control) fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub(in crate::overlay::computer_control) fn contains(self, (x, y): (i32, i32)) -> bool {
        (self.left..self.left + self.width).contains(&x)
            && (self.top..self.top + self.height).contains(&y)
    }

    /// About a small button, for a place that has no size of its own.
    pub(in crate::overlay::computer_control) fn around((x, y): (i32, i32)) -> Self {
        Self {
            left: x - 14,
            top: y - 14,
            width: 28,
            height: 28,
        }
    }

    /// The button around a word is somewhat larger than the word.
    pub(in crate::overlay::computer_control) fn with_margin(self) -> Self {
        Self {
            left: self.left - 2 * self.height,
            top: self.top - self.height / 2,
            width: self.width + 4 * self.height,
            height: 2 * self.height,
        }
    }

    /// The part of `self` inside `other`; empty when they do not touch.
    pub(in crate::overlay::computer_control) fn clipped_to(self, other: Self) -> Self {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        let right = (self.left + self.width).min(other.left + other.width);
        let bottom = (self.top + self.height).min(other.top + other.height);
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }
}

/// One monitor. The model addresses it with coordinates from 0 to 1000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay::computer_control) struct Screen {
    pub area: Area,
    /// Counted from 1, left to right.
    pub number: usize,
    pub count: usize,
}

impl Screen {
    /// Columns and rows of [`Self::glance`].
    pub(in crate::overlay::computer_control) const GLANCE: (i32, i32) = GLANCE;

    /// The monitor the user works on: the one with the foreground window, or
    /// the pointer when nothing is in front.
    pub(in crate::overlay::computer_control) fn in_use() -> Result<Self> {
        let monitor = unsafe {
            let foreground = GetForegroundWindow();
            if foreground.is_invalid() {
                let mut pointer = POINT::default();
                let _ = GetCursorPos(&mut pointer);
                MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST)
            }
        };
        let area = monitor_area(monitor).ok_or_else(|| anyhow!("no monitor is available"))?;
        let all = Self::all();
        Ok(all
            .iter()
            .find(|screen| screen.area == area)
            .copied()
            .unwrap_or(Self {
                area,
                number: 1,
                count: 1,
            }))
    }

    pub(in crate::overlay::computer_control) fn all() -> Vec<Self> {
        let mut areas: Vec<Area> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(collect_monitor),
                LPARAM(&raw mut areas as isize),
            );
        }
        areas.sort_by_key(|area| (area.left, area.top));
        let count = areas.len();
        areas
            .into_iter()
            .enumerate()
            .map(|(index, area)| Self {
                area,
                number: index + 1,
                count,
            })
            .collect()
    }

    /// The monitor that the middle of `area` is on.
    pub(in crate::overlay::computer_control) fn with(area: Area) -> Option<Self> {
        let mut all = Self::all().into_iter();
        all.find(|screen| screen.area.contains(area.center()))
    }

    /// All of it but the taskbar.
    pub(in crate::overlay::computer_control) fn work_area(self) -> Area {
        let (x, y) = self.area.center();
        let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        monitor_info(monitor).map_or(self.area, |info| Area::from_rect(info.rcWork))
    }

    pub(in crate::overlay::computer_control) fn to_pixels(self, x: f64, y: f64) -> (i32, i32) {
        let along = |value: f64, start: i32, size: i32| {
            let offset = (value.clamp(0.0, 1000.0) / 1000.0 * f64::from(size)).round() as i32;
            start + offset.min(size - 1)
        };
        (
            along(x, self.area.left, self.area.width),
            along(y, self.area.top, self.area.height),
        )
    }

    pub(in crate::overlay::computer_control) fn to_model(self, (x, y): (i32, i32)) -> (i32, i32) {
        let along = |value: i32, start: i32, size: i32| {
            (f64::from(value - start) / f64::from(size.max(1)) * 1000.0).round() as i32
        };
        (
            along(x, self.area.left, self.area.width),
            along(y, self.area.top, self.area.height),
        )
    }

    /// The picture of the monitor, ready to send.
    pub(in crate::overlay::computer_control) fn picture(self) -> Result<Vec<u8>> {
        self.picture_marked(None)
    }

    /// Picture of the monitor with an optional red calibration crosshair at
    /// `pointer_px` stamped directly onto BGRA pixels before WIC encoding.
    pub(in crate::overlay::computer_control) fn picture_marked(
        self,
        pointer_px: Option<(i32, i32)>,
    ) -> Result<Vec<u8>> {
        let (width, height) = picture_size(self.area.width, self.area.height);
        let mut pixels = copy_for_model(self.area, width, height)?;
        if let Some((px, py)) = pointer_px
            && self.area.contains((px, py))
        {
            let cx = (px - self.area.left) * width / self.area.width.max(1);
            let cy = (py - self.area.top) * height / self.area.height.max(1);
            super::annotate::draw_crosshair_bgra(
                &mut pixels,
                width as usize,
                height as usize,
                cx,
                cy,
            );
        }
        pictures::jpeg(&pixels, width as u32, height as u32, JPEG_QUALITY)
    }

    /// A picture of `area` for the local visual grounder, pixel by pixel unless
    /// that is more than it reads in good time.
    pub(in crate::overlay::computer_control) fn picture_within(
        self,
        area: Area,
        longest: i32,
    ) -> Result<Vec<u8>> {
        let area = area.clipped_to(self.area);
        let (width, height) = grounder_size(area.width, area.height, longest);
        let pixels = copy_for_model(area, width, height)?;
        pictures::jpeg(&pixels, width as u32, height as u32, GROUNDER_QUALITY)
    }

    /// `size` around a place, moved so that it stays on this monitor.
    pub(in crate::overlay::computer_control) fn piece_around(
        self,
        (x, y): (i32, i32),
        (width, height): (i32, i32),
    ) -> Area {
        let whole = self.area;
        let (width, height) = (width.min(whole.width), height.min(whole.height));
        let within = |middle: i32, size: i32, start: i32, whole: i32| {
            (middle - size / 2).clamp(start, start + whole - size)
        };
        Area {
            left: within(x, width, whole.left, whole.width),
            top: within(y, height, whole.top, whole.height),
            width,
            height,
        }
    }

    /// A sharp cropped picture of a sub-region given in 0..1000 full-screen
    /// coordinates (`left < right`, `top < bottom`), upscaled when small so
    /// dense grids, icons, or labels remain clearly readable.
    pub(in crate::overlay::computer_control) fn crop_picture(
        self,
        left: f64,
        top: f64,
        right: f64,
        bottom: f64,
    ) -> Result<(Area, Vec<u8>)> {
        let (x0, y0) = self.to_pixels(left, top);
        let (x1, y1) = self.to_pixels(right, bottom);
        let raw = Area {
            left: x0.min(x1),
            top: y0.min(y1),
            width: (x1 - x0).abs().max(32),
            height: (y1 - y0).abs().max(32),
        }
        .clipped_to(self.area);
        ensure!(!raw.is_empty(), "requested crop region is empty");
        let (out_w, out_h) = crop_output_size(raw.width, raw.height);
        let pixels = copy_for_model(raw, out_w, out_h)?;
        let jpeg = pictures::jpeg(&pixels, out_w as u32, out_h as u32, 0.85)?;
        Ok((raw, jpeg))
    }

    /// Current mouse cursor position in model 0..1000 coordinates when on this monitor.
    pub(in crate::overlay::computer_control) fn cursor_model(self) -> Option<(i32, i32)> {
        let mut pointer = POINT::default();
        unsafe { GetCursorPos(&mut pointer) }.ok()?;
        self.area
            .contains((pointer.x, pointer.y))
            .then(|| self.to_model((pointer.x, pointer.y)))
    }

    /// A tiny gray copy for change detection. What our own drawings cover is
    /// `UNSEEN`: their motion says nothing about the app underneath.
    pub(in crate::overlay::computer_control) fn glance(self) -> Result<Vec<u8>> {
        let pixels = copy_scaled(self.area, GLANCE.0, GLANCE.1)?;
        let gray = |[blue, green, red, _]: &[u8; 4]| {
            ((u16::from(*blue) + 2 * u16::from(*green) + u16::from(*red)) / 4) as u8
        };
        let mut cells: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| gray(pixel).min(UNSEEN - 1))
            .collect();
        for area in crate::overlay::computer_control::orb::covered() {
            self.hide(area, &mut cells);
        }
        Ok(cells)
    }

    /// An enlarged piece of the screen around a place, and where it lies.
    pub(in crate::overlay::computer_control) fn close_up(
        self,
        place: (i32, i32),
    ) -> Result<(Area, Vec<u8>)> {
        let area = self.piece_around(place, CLOSE_UP);
        let (width, height) = (area.width, area.height);
        let pixels = copy_for_model(area, width * 2, height * 2)?;
        let jpeg = pictures::jpeg(&pixels, width as u32 * 2, height as u32 * 2, JPEG_QUALITY)?;
        Ok((area, jpeg))
    }

    /// What is on the screen, sharp enough to notice a line of text.
    pub(in crate::overlay::computer_control) fn fine_look(self) -> Result<FineLook> {
        let size = (self.area.width / 2, self.area.height / 2);
        Ok(FineLook {
            screen: self,
            width: size.0,
            pixels: copy_scaled(self.area, size.0, size.1)?,
        })
    }

    fn hide(self, covered: Area, cells: &mut [u8]) {
        let covered = covered.clipped_to(self.area);
        if covered.is_empty() {
            return;
        }
        let (columns, rows) = GLANCE;
        let first = |start: i32, size: i32, count: i32| start * count / size;
        let last = |end: i32, size: i32, count: i32| ((end * count - 1) / size).min(count - 1);
        let (left, top) = (covered.left - self.area.left, covered.top - self.area.top);
        let (width, height) = (self.area.width, self.area.height);
        for row in first(top, height, rows)..=last(top + covered.height, height, rows) {
            let start = row * columns;
            let from = start + first(left, width, columns);
            let to = start + last(left + covered.width, width, columns);
            cells[from as usize..=to as usize].fill(UNSEEN);
        }
    }
}

pub(in crate::overlay::computer_control) struct FineLook {
    screen: Screen,
    width: i32,
    pixels: Vec<u8>,
}

impl FineLook {
    /// Whether more than a blinking cursor is new, our own drawings aside.
    pub(in crate::overlay::computer_control) fn shows_more_than(&self, before: &Self) -> bool {
        let ours = crate::overlay::computer_control::orb::covered();
        let is_ours = |index: usize| {
            let index = index as i32;
            let point = (
                self.screen.area.left + index % self.width * 2,
                self.screen.area.top + index / self.width * 2,
            );
            ours.iter().any(|area| area.contains(point))
        };
        let (now, before) = (
            self.pixels.as_chunks::<4>().0,
            before.pixels.as_chunks::<4>().0,
        );
        now.len() != before.len()
            || now
                .iter()
                .zip(before)
                .enumerate()
                .filter(|(_, (now, before))| is_other(now, before))
                .filter(|(index, _)| !is_ours(*index))
                .nth(A_FEW_LETTERS)
                .is_some()
    }
}

fn is_other(now: &[u8; 4], before: &[u8; 4]) -> bool {
    (0..3).any(|channel| now[channel].abs_diff(before[channel]) > OTHER_COLOR)
}

fn picture_size(width: i32, height: i32) -> (i32, i32) {
    let short = width.min(height).max(1);
    if short <= PICTURE_SHORT_EDGE {
        return (width, height);
    }
    let scale = f64::from(PICTURE_SHORT_EDGE) / f64::from(short);
    let scaled = |value: i32| (f64::from(value) * scale).round().max(1.0) as i32;
    (scaled(width), scaled(height))
}

/// No side longer than `longest`, and no more pixels than a wide screen of that
/// width: the time an answer takes grows with them, on an upright monitor too.
fn grounder_size(width: i32, height: i32, longest: i32) -> (i32, i32) {
    let (width_f, height_f) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let longest = f64::from(longest.max(1));
    let by_side = longest / width_f.max(height_f);
    let by_pixels = (longest * longest * 0.625 / (width_f * height_f)).sqrt();
    let scale = by_side.min(by_pixels);
    if scale >= 1.0 {
        return (width, height);
    }
    let even = |value: f64| ((value * scale).round() as i32 & !1).max(2);
    (even(width_f), even(height_f))
}

fn crop_output_size(width: i32, height: i32) -> (i32, i32) {
    let long = width.max(height).max(1);
    let short = width.min(height).max(1);
    if short > PICTURE_SHORT_EDGE {
        return picture_size(width, height);
    }
    let scale = (f64::from(PICTURE_SHORT_EDGE) / f64::from(short))
        .min(2.0)
        .min(1440.0 / f64::from(long))
        .max(1.0);
    let scaled = |value: i32| (f64::from(value) * scale).round().max(1.0) as i32;
    (scaled(width), scaled(height))
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let areas = unsafe { &mut *(data.0 as *mut Vec<Area>) };
    areas.extend(monitor_area(monitor));
    true.into()
}

fn monitor_area(monitor: HMONITOR) -> Option<Area> {
    monitor_info(monitor).map(|info| Area::from_rect(info.rcMonitor))
}

fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info)
}

/// Copy `area` of the desktop into a `width` x `height` top-down BGRA buffer.
/// Without the label beside the orb. It names what is being done, and models
/// that see it take it for a button of the program that does just that.
pub(super) fn copy_for_model(area: Area, width: i32, height: i32) -> Result<Vec<u8>> {
    #[cfg(test)]
    crate::overlay::computer_control::hands::fence::check_sight()?;
    let mut pixels = copy_scaled(area, width, height)?;
    for own in crate::overlay::computer_control::orb::own_writing() {
        let own = own.clipped_to(area);
        let along = |at: i32, start: i32, size: i32, whole: i32| (at - start) * size / whole;
        let columns = along(own.left, area.left, width, area.width)
            ..along(own.left + own.width, area.left, width, area.width);
        let rows = along(own.top, area.top, height, area.height)
            ..along(own.top + own.height, area.top, height, area.height);
        paint_over(&mut pixels, width as usize, columns, rows);
    }
    Ok(pixels)
}

/// Every line goes on with what lies beside it.
fn paint_over(pixels: &mut [u8], width: usize, columns: Range<i32>, rows: Range<i32>) {
    if columns.is_empty() {
        return;
    }
    let (from, to) = (columns.start as usize, columns.end as usize);
    let beside = if from > 0 {
        from - 1
    } else {
        to.min(width - 1)
    };
    for row in rows {
        let line = &mut pixels.as_chunks_mut::<4>().0[row as usize * width..][..width];
        let colour = line[beside];
        line[from..to].fill(colour);
    }
}

pub(super) fn copy_bgra(area: Area, width: i32, height: i32) -> Result<Vec<u8>> {
    copy_scaled(area, width, height)
}

fn copy_scaled(area: Area, width: i32, height: i32) -> Result<Vec<u8>> {
    ensure!(!area.is_empty(), "the monitor has no size");
    unsafe {
        let desktop = WindowDc::get(None).context("open the desktop")?;
        let memory =
            MemoryDc::create_compatible(Some(desktop.raw())).context("create a drawing context")?;
        let format = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            Some(desktop.raw()),
            &format,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        )
        .context("create the picture buffer")?;
        let bitmap = OwnedGdiObject::from_raw(bitmap.into()).context("own the picture buffer")?;
        let selected = SelectedObject::select(memory.raw(), bitmap.raw())
            .context("select the picture buffer")?;
        SetStretchBltMode(memory.raw(), HALFTONE);
        let _ = SetBrushOrgEx(memory.raw(), 0, 0, None);
        StretchBlt(
            memory.raw(),
            0,
            0,
            width,
            height,
            Some(desktop.raw()),
            area.left,
            area.top,
            area.width,
            area.height,
            SRCCOPY,
        )
        .ok()
        .context("copy the screen")?;
        drop(selected);
        Ok(std::slice::from_raw_parts(bits.cast::<u8>(), (width * height * 4) as usize).to_vec())
    }
}

#[cfg(test)]
mod tests;
