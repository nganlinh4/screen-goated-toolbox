//! Sharp pictures of a window, or of a part of it, pixel by pixel. A window
//! paints itself, so what lies over it is not in the picture.

use anyhow::{Context, Result, bail};

use super::capture::{Area, copy_for_model};
use super::pictures::Pixels;
use super::windows::Window;
use crate::overlay::screen_record::print_window;

/// A window as it painted itself.
pub(in crate::overlay::computer_control) struct Portrait {
    area: Area,
    pixels: Pixels,
}

impl Window {
    pub(in crate::overlay::computer_control) fn portrait(&self) -> Result<Portrait> {
        #[cfg(test)]
        crate::overlay::computer_control::hands::fence::check_window(self)?;
        if self.minimized {
            bail!("{:?} is minimized; restore it first", self.title);
        }
        let (whole, seen) = (self.drawn_area(), self.area);
        let size = (whole.width, whole.height);
        let painted = print_window(self.handle(), size, size).and_then(|rows| {
            Pixels {
                width: size.0 as u32,
                height: size.1 as u32,
                rows,
            }
            .piece(
                (seen.left - whole.left, seen.top - whole.top),
                (seen.width, seen.height),
            )
        });
        let pixels = match painted {
            Some(pixels) if !pixels.is_blank() => pixels,
            _ if self.is_in_front() => Pixels::of_screen(seen)?,
            _ => bail!(
                "{:?} paints itself only when it is in front; bring it there first",
                self.title
            ),
        };
        Ok(Portrait { area: seen, pixels })
    }
}

impl Portrait {
    pub(in crate::overlay::computer_control) fn whole(self) -> Pixels {
        self.pixels
    }

    /// The part at a place of the desktop.
    pub(in crate::overlay::computer_control) fn part(&self, at: Area) -> Result<Pixels> {
        let from = (at.left - self.area.left, at.top - self.area.top);
        let piece = self.pixels.piece(from, (at.width, at.height));
        piece.context("it lies outside of its window")
    }
}

impl Pixels {
    /// What is to be seen there, without what the assistant wrote over it.
    pub(in crate::overlay::computer_control) fn of_screen(area: Area) -> Result<Self> {
        Ok(Self {
            width: area.width.max(0) as u32,
            height: area.height.max(0) as u32,
            rows: copy_for_model(area, area.width, area.height)?,
        })
    }
}
