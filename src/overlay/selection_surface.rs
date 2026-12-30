//! Frozen and transparent selection rendering shared by both capture modes.
//! A cached frame may be reused only after both painting and presentation succeed.
mod damage;
mod pixels;
#[cfg(test)]
mod tests;

use super::cached_dib::CachedDib;
use crate::screen_capture::GdiCapture;
use crate::win_gdi::{MemoryDc, SelectedObject, WindowDc};
use crate::win_raii::lock_unpoisoned;
use damage::{Damage, local_selection};
use pixels::Shade;
pub(super) use pixels::dim_pixels;
use std::sync::Mutex;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

type Decorate = fn(&mut [u32], i32, i32, u8);
type WithCapture = fn(&mut dyn FnMut(&GdiCapture));

pub(super) struct Frame {
    pub selection: Option<RECT>,
    pub dim: u8,
    pub opacity: u8,
    pub decorate: Option<Decorate>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Source {
    window: isize,
    bitmap: isize,
    origin: (i32, i32),
}

#[derive(Clone, Copy)]
struct Presented {
    source: Source,
    dim: u8,
    opacity: u8,
    selection: Option<RECT>,
}

struct Buffer {
    dib: CachedDib,
    previous: Option<Presented>,
}

pub(super) struct SelectionSurface(Mutex<Buffer>);

impl SelectionSurface {
    pub const fn new() -> Self {
        Self(Mutex::new(Buffer {
            dib: CachedDib::empty(),
            previous: None,
        }))
    }

    #[cfg(test)]
    pub fn test_pixels(&self) -> Vec<u8> {
        lock_unpoisoned(&self.0).dib.test_pixels()
    }

    pub fn release(&self) {
        let mut buffer = lock_unpoisoned(&self.0);
        buffer.previous = None;
        buffer.dib.release();
    }

    /// A new capture may recycle a handle even before the fade has ended.
    pub fn invalidate(&self) {
        lock_unpoisoned(&self.0).previous = None;
    }

    pub fn draw(&self, hwnd: HWND, frame: Frame, with_capture: WithCapture) {
        let (x, y, w, h) = super::shell_policy::virtual_screen_rect();
        let origin = (x, y);
        let size = (w, h);
        let selection = frame.selection.and_then(|r| local_selection(r, origin));
        let mut buffer = lock_unpoisoned(&self.0);
        let previous = buffer.previous.take();
        let Some(recreated) = buffer.dib.ensure(w, h) else {
            return;
        };
        // Editor controls may paint anywhere outside the rectangle.
        let previous = previous.filter(|_| !recreated && frame.decorate.is_none());
        let Some(screen) = WindowDc::get(None) else {
            return;
        };
        let Some(dest) = MemoryDc::create_compatible(Some(screen.raw())) else {
            return;
        };
        // SAFETY: The DIB stays locked and the selection is undone before the DC drops.
        let Some(_selected) =
            (unsafe { SelectedObject::select(dest.raw(), buffer.dib.bitmap().into()) })
        else {
            return;
        };

        let mut frozen = None;
        let mut unchanged = false;
        let mut dirty = None;
        if frame.dim != 0 {
            // The owner keeps the source bitmap alive for the copy only. Release
            // its lock before shading pixels or calling the window manager.
            with_capture(&mut |capture| {
                if capture.origin != origin || (capture.width, capture.height) != size {
                    return;
                }
                let source = Source {
                    window: hwnd.0 as isize,
                    bitmap: capture.hbitmap.0 as isize,
                    origin,
                };
                if let Some(prior) = previous.filter(|p| p.source == source) {
                    let fading = prior.dim != frame.dim || prior.opacity != frame.opacity;
                    if !fading && prior.selection == selection {
                        unchanged = true;
                        return;
                    }
                    dirty = Damage::between(prior.selection, selection, size, fading);
                }
                if copy_source(
                    dest.raw(),
                    capture.hbitmap,
                    dirty.unwrap_or(Damage::full(size)),
                ) {
                    frozen = Some(Presented {
                        source,
                        selection,
                        dim: frame.dim,
                        opacity: frame.opacity,
                    });
                } else {
                    dirty = None;
                }
            });
        }
        if unchanged {
            buffer.previous = previous;
            return;
        }

        // SAFETY: ensure created a top-down 32-bit DIB of this size. The guard
        // owns all pixel access, and copy_source flushed GDI before returning.
        let pixels = unsafe {
            std::slice::from_raw_parts_mut(buffer.dib.bits().cast(), w as usize * h as usize)
        };
        let shade = Shade {
            frozen: frozen.is_some(),
            alpha: frame.dim,
        };
        for part in dirty.unwrap_or(Damage::full(size)).parts() {
            shade.paint(pixels, w, selection, part);
        }
        if let Some(paint) = frame.decorate {
            paint(pixels, w, h, frame.dim);
        }
        if present(
            hwnd,
            screen.raw(),
            dest.raw(),
            origin,
            size,
            frame.opacity,
            dirty.filter(|d| d.bounds != Damage::full(size).bounds),
        ) && frame.decorate.is_none()
        {
            buffer.previous = frozen;
        }
    }
}

fn copy_source(dest: HDC, bitmap: HBITMAP, damage: Damage) -> bool {
    let Some(source) = MemoryDc::create_compatible(Some(dest)) else {
        return false;
    };
    // SAFETY: The caller owns both bitmaps for this call. All copies use
    // surface-local rectangles within the matching source and destination.
    unsafe {
        let Some(_selected) = SelectedObject::select(source.raw(), bitmap.into()) else {
            return false;
        };
        let copied = damage.parts().all(|r| {
            BitBlt(
                dest,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                Some(source.raw()),
                r.left,
                r.top,
                SRCCOPY,
            )
            .is_ok()
        });
        GdiFlush().as_bool() && copied
    }
}

fn present(
    hwnd: HWND,
    screen: HDC,
    source: HDC,
    origin: (i32, i32),
    size: (i32, i32),
    opacity: u8,
    dirty: Option<Damage>,
) -> bool {
    let position = POINT {
        x: origin.0,
        y: origin.1,
    };
    let size = SIZE {
        cx: size.0,
        cy: size.1,
    };
    let start = POINT::default();
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: opacity,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    // SAFETY: Both device contexts and all update fields outlive the calls.
    unsafe {
        if let Some(dirty) = dirty {
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                hdcDst: screen,
                pptDst: &position,
                psize: &size,
                hdcSrc: source,
                pptSrc: &start,
                crKey: COLORREF(0),
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: &dirty.bounds,
            };
            if UpdateLayeredWindowIndirect(hwnd, &info).as_bool() {
                return true;
            }
        }
        UpdateLayeredWindow(
            hwnd,
            Some(screen),
            Some(&position),
            Some(&size),
            Some(source),
            Some(&start),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
        .is_ok()
    }
}
