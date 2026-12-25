//! Pictures as files, with Windows' own encoders and readers. The `image` crate
//! took 235 ms for a picture in a development build, and every answer waits for
//! it. Windows also reads every format that the programs of the user can.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGR, GUID_WICPixelFormat32bppPBGRA,
    IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{HSTRING, Interface, PWSTR, w};

use crate::com_scope::ComScope;

/// Rows of blue, green, red and an unused byte, the top row first.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay::computer_control) struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rows: Vec<u8>,
}

#[derive(Clone, Copy)]
enum Format {
    Jpeg(f32),
    Png,
}

pub(super) fn jpeg(pixels: &[u8], width: u32, height: u32, quality: f32) -> Result<Vec<u8>> {
    encode(pixels, width, height, Format::Jpeg(quality))
}

impl Pixels {
    pub(in crate::overlay::computer_control) fn jpeg(&self, quality: f32) -> Result<Vec<u8>> {
        jpeg(&self.rows, self.width, self.height, quality)
    }

    pub(in crate::overlay::computer_control) fn png(&self) -> Result<Vec<u8>> {
        encode(&self.rows, self.width, self.height, Format::Png)
    }

    /// The picture in a file, at most `longest` pixels wide and high. What is
    /// see-through becomes white.
    pub(in crate::overlay::computer_control) fn read(path: &Path, longest: u32) -> Result<Self> {
        let _com = ComScope::enter(COINIT_MULTITHREADED)?;
        unsafe {
            let factory = factory()?;
            let frame = factory
                .CreateDecoderFromFilename(
                    &HSTRING::from(path),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .and_then(|decoder| decoder.GetFrame(0))
                .with_context(|| format!("{} is no picture that can be read", path.display()))?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            let (width, height) = fitted((width, height), longest);
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&frame, width, height, WICBitmapInterpolationModeFant)?;
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let mut rows = vec![0; width as usize * height as usize * 4];
            converter.cast::<IWICBitmapSource>()?.CopyPixels(
                std::ptr::null(),
                width * 4,
                &mut rows,
            )?;
            on_white(&mut rows);
            Ok(Self {
                width,
                height,
                rows,
            })
        }
    }

    /// A piece of it, clipped to what there is.
    pub(super) fn piece(
        &self,
        (left, top): (i32, i32),
        (width, height): (i32, i32),
    ) -> Option<Self> {
        let within = |at: i32, most: u32| at.clamp(0, most as i32) as usize;
        let columns = within(left, self.width)..within(left + width, self.width);
        let lines = within(top, self.height)..within(top + height, self.height);
        if columns.is_empty() || lines.is_empty() {
            return None;
        }
        let row = self.width as usize * 4;
        Some(Self {
            width: columns.len() as u32,
            height: lines.len() as u32,
            rows: lines
                .flat_map(|line| &self.rows[line * row..][columns.start * 4..columns.end * 4])
                .copied()
                .collect(),
        })
    }

    /// Whether all of it has one colour, which is what a window gives that does
    /// not paint itself for others.
    pub(super) fn is_blank(&self) -> bool {
        let (pixels, _) = self.rows.as_chunks::<4>();
        let colour = |pixel: &[u8; 4]| [pixel[0], pixel[1], pixel[2]];
        let first = pixels.first().map(colour);
        pixels.iter().all(|pixel| Some(colour(pixel)) == first)
    }
}

/// Smaller in the same shape, never larger.
fn fitted((width, height): (u32, u32), longest: u32) -> (u32, u32) {
    let share = (f64::from(longest) / f64::from(width.max(height).max(1))).min(1.0);
    let side = |length: u32| ((f64::from(length) * share).round() as u32).max(1);
    (side(width), side(height))
}

/// The colours are weighted with their strength already.
fn on_white(rows: &mut [u8]) {
    for pixel in rows.as_chunks_mut::<4>().0 {
        let white = 255 - pixel[3];
        for colour in &mut pixel[..3] {
            *colour = colour.saturating_add(white);
        }
    }
}

fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
        .context("start the picture encoder")
}

fn encode(pixels: &[u8], width: u32, height: u32, format: Format) -> Result<Vec<u8>> {
    ensure!(
        !pixels.is_empty() && pixels.len() == width as usize * height as usize * 4,
        "the picture is incomplete"
    );
    let _com = ComScope::enter(COINIT_MULTITHREADED)?;
    unsafe {
        let factory = factory()?;
        let stream = CreateStreamOnHGlobal(Default::default(), true)?;
        let container = match format {
            Format::Jpeg(_) => GUID_ContainerFormatJpeg,
            Format::Png => GUID_ContainerFormatPng,
        };
        let encoder = factory.CreateEncoder(&container, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.context("the encoder gave no frame")?;
        if let (Format::Jpeg(quality), Some(options)) = (format, &options) {
            set_quality(options, quality)?;
        }
        frame.Initialize(options.as_ref())?;
        frame.SetSize(width, height)?;
        let mut stored = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut stored)?;
        let picture = factory.CreateBitmapFromMemory(
            width,
            height,
            &GUID_WICPixelFormat32bppBGR,
            width * 4,
            pixels,
        )?;
        frame.WriteSource(&picture, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut size = 0;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut file = vec![0; size as usize];
        let mut read = 0;
        stream
            .Read(file.as_mut_ptr().cast(), size as u32, Some(&mut read))
            .ok()?;
        ensure!(u64::from(read) == size, "the picture was cut off");
        Ok(file)
    }
}

unsafe fn set_quality(options: &IPropertyBag2, quality: f32) -> Result<()> {
    let option = PROPBAG2 {
        pstrName: PWSTR(w!("ImageQuality").as_ptr().cast_mut()),
        ..Default::default()
    };
    unsafe { options.Write(1, &option, &VARIANT::from(quality))? };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Left half red, right half blue.
    fn halves(width: u32, height: u32) -> Pixels {
        let colour = |at: u32| match at % width < width / 2 {
            true => [0, 0, 255, 0],
            false => [255, 0, 0, 0],
        };
        Pixels {
            width,
            height,
            rows: (0..width * height).flat_map(colour).collect(),
        }
    }

    #[test]
    fn colors_and_places_survive() {
        let (width, height) = (64_u32, 32_u32);
        let jpeg = halves(width, height).jpeg(0.8).unwrap();
        let read = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
            .unwrap()
            .to_rgb8();
        assert_eq!(read.dimensions(), (width, height));
        let (left, right) = (read.get_pixel(8, 16).0, read.get_pixel(56, 16).0);
        assert!(left[0] > 200 && left[2] < 60, "{left:?}");
        assert!(right[2] > 200 && right[0] < 60, "{right:?}");
    }

    #[test]
    fn an_incomplete_picture_is_refused() {
        assert!(jpeg(&[0; 12], 2, 2, 0.8).is_err());
        assert!(jpeg(&[], 0, 0, 0.8).is_err());
    }

    #[test]
    fn a_file_keeps_every_pixel_and_is_read_no_larger_than_asked() {
        let folder = std::env::temp_dir().join(format!("sgt-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("그림 halves.png");
        let whole = halves(64, 32);
        std::fs::write(&path, whole.png().unwrap()).unwrap();
        let same = Pixels::read(&path, 100).unwrap();
        let colours = |it: &Pixels| -> Vec<[u8; 3]> {
            let (pixels, _) = it.rows.as_chunks::<4>();
            pixels.iter().map(|it| [it[0], it[1], it[2]]).collect()
        };
        assert_eq!((same.width, same.height), (64, 32));
        assert_eq!(colours(&same), colours(&whole));
        let small = Pixels::read(&path, 16).unwrap();
        assert_eq!((small.width, small.height), (16, 8));
        assert!(Pixels::read(&folder.join("none.png"), 16).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_piece_is_clipped_to_the_picture() {
        let whole = halves(64, 32);
        let right = whole.piece((40, 10), (100, 5)).unwrap();
        assert_eq!((right.width, right.height), (24, 5));
        assert_eq!(right.rows[..4], [255, 0, 0, 0]);
        assert!(right.is_blank() && !whole.is_blank());
        assert!(whole.piece((64, 0), (5, 5)).is_none());
        assert!(whole.piece((-9, 0), (5, 5)).is_none());
    }

    #[test]
    fn what_is_see_through_becomes_white() {
        let mut rows = vec![0, 0, 0, 0, 10, 20, 30, 255];
        on_white(&mut rows);
        assert_eq!(rows, [255, 255, 255, 0, 10, 20, 30, 255]);
        assert_eq!(fitted((4000, 1000), 1000), (1000, 250));
        assert_eq!(fitted((40, 10), 1000), (40, 10));
    }
}
