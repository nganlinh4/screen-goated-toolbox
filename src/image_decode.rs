//! Bounded image decoding and encoding backed by PNG + Windows Imaging
//! Component (WIC), eliminating bundled JPEG/WebP/BMP codec crates from the host.

use anyhow::{Context as _, Result, bail, ensure};
use image::{DynamicImage, RgbaImage};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppRGBA, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    WICJpegYCrCbSubsampling444,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{PWSTR, w};

use crate::com_scope::ComScope;

#[cfg(not(feature = "recorder-worker"))]
mod host;
#[cfg(not(feature = "recorder-worker"))]
pub use host::*;

pub(crate) const MAX_ENCODED_BYTES: usize = 256 * 1024 * 1024;
pub(crate) const MAX_AXIS: u32 = 32_768;
pub(crate) const MAX_PIXELS: u64 = 100_000_000;

/// Decode a still image. PNG decodes in Rust; JPEG/WebP/BMP/GIF/TIFF/HEIF
/// decode natively via Windows Imaging Component.
pub fn load_from_memory(bytes: &[u8]) -> Result<DynamicImage> {
    if bytes.len() > MAX_ENCODED_BYTES {
        bail!("encoded image exceeds the {} byte limit", MAX_ENCODED_BYTES);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && let Ok(image) = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
    {
        validate_dimensions(image.width(), image.height())?;
        return Ok(image);
    }
    decode_with_wic(bytes).context("Windows image decoder rejected the image")
}

/// Read image dimensions without allocating pixel buffers.
pub fn dimensions_from_memory(bytes: &[u8]) -> Result<(u32, u32)> {
    if bytes.len() > MAX_ENCODED_BYTES {
        bail!("encoded image exceeds the {} byte limit", MAX_ENCODED_BYTES);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && let Ok(dims) =
            image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png)
                .into_dimensions()
    {
        return Ok(dims);
    }
    let _com = ComScope::enter(COINIT_MULTITHREADED)?;
    let factory: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }?;
    let stream = unsafe { factory.CreateStream() }?;
    unsafe { stream.InitializeFromMemory(bytes) }?;
    let decoder = unsafe {
        factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
    }?;
    let frame = unsafe { decoder.GetFrame(0) }?;
    let (mut width, mut height) = (0_u32, 0_u32);
    unsafe { frame.GetSize(&mut width, &mut height) }?;
    Ok((width, height))
}

/// The colours of an image without transparency.
fn opaque_rgb(image: &RgbaImage) -> Option<Vec<u8>> {
    let pixels = image.as_raw().as_chunks::<4>().0;
    if pixels.iter().any(|pixel| pixel[3] != 255) {
        return None;
    }
    let mut rgb = Vec::with_capacity(pixels.len() * 3);
    for pixel in pixels {
        rgb.extend_from_slice(&pixel[..3]);
    }
    Some(rgb)
}

/// Encode an RGB8 buffer to JPEG using Windows WIC (`quality` in `1..=100`).
pub fn encode_jpeg_rgb(rgb: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>> {
    encode_jpeg_wic(rgb, width, height, 3, quality)
}

/// Encode an RGBA8 buffer to JPEG using Windows WIC (`quality` in `1..=100`).
pub fn encode_jpeg_rgba(rgba: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>> {
    encode_jpeg_wic(rgba, width, height, 4, quality)
}

/// Encode a `DynamicImage` to JPEG using Windows WIC (`quality` in `1..=100`).
pub fn encode_jpeg_image(image: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let rgb = image.to_rgb8();
    encode_jpeg_rgb(rgb.as_raw(), rgb.width(), rgb.height(), quality)
}

pub(crate) fn validate_dimensions(width: u32, height: u32) -> Result<()> {
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if width == 0 || height == 0 || width > MAX_AXIS || height > MAX_AXIS || pixels > MAX_PIXELS {
        bail!("image dimensions {width}x{height} exceed the decode limits");
    }
    Ok(())
}

fn encode_jpeg_wic(
    pixels: &[u8],
    width: u32,
    height: u32,
    channels: usize,
    quality: u8,
) -> Result<Vec<u8>> {
    let pixel_count = usize::try_from(width)
        .ok()
        .and_then(|w| w.checked_mul(usize::try_from(height).ok()?))
        .context("JPEG buffer size overflow")?;
    let expected_len = pixel_count
        .checked_mul(channels)
        .context("JPEG buffer size overflow")?;
    ensure!(
        width > 0 && height > 0 && pixels.len() == expected_len,
        "JPEG pixel buffer does not match dimensions"
    );
    let bgr_stride = width.checked_mul(3).context("JPEG row stride overflow")?;
    let mut bgr = Vec::with_capacity(pixel_count * 3);
    for px in pixels.chunks_exact(channels) {
        bgr.push(px[2]);
        bgr.push(px[1]);
        bgr.push(px[0]);
    }
    let _com = ComScope::enter(COINIT_MULTITHREADED)?;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = CreateStreamOnHGlobal(Default::default(), true)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.context("WIC JPEG encoder returned no frame")?;
        if let Some(options) = &options {
            let quality_f32 = (f32::from(quality.clamp(1, 100)) / 100.0).clamp(0.01, 1.0);
            set_jpeg_options(options, quality_f32, quality >= 85)?;
        }
        frame.Initialize(options.as_ref())?;
        frame.SetSize(width, height)?;
        let mut stored = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut stored)?;
        frame.WritePixels(height, bgr_stride, &bgr)?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut size = 0_u64;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0_u8; size as usize];
        let mut read = 0_u32;
        stream
            .Read(out.as_mut_ptr().cast(), size as u32, Some(&mut read))
            .ok()?;
        ensure!(u64::from(read) == size, "truncated WIC JPEG stream");
        Ok(out)
    }
}

unsafe fn set_jpeg_options(options: &IPropertyBag2, quality: f32, use_444: bool) -> Result<()> {
    let quality_opt = PROPBAG2 {
        pstrName: PWSTR(w!("ImageQuality").as_ptr().cast_mut()),
        ..Default::default()
    };
    unsafe { options.Write(1, &quality_opt, &VARIANT::from(quality))? };
    if use_444 {
        let subsampling_opt = PROPBAG2 {
            pstrName: PWSTR(w!("JpegYCrCbSubsampling").as_ptr().cast_mut()),
            ..Default::default()
        };
        let _ = unsafe {
            options.Write(
                1,
                &subsampling_opt,
                &VARIANT::from(WICJpegYCrCbSubsampling444.0 as u8),
            )
        };
    }
    Ok(())
}

fn decode_with_wic(bytes: &[u8]) -> Result<DynamicImage> {
    let _com = ComScope::enter(COINIT_MULTITHREADED)?;
    let factory: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }?;
    let stream = unsafe { factory.CreateStream() }?;
    unsafe { stream.InitializeFromMemory(bytes) }?;
    let decoder = unsafe {
        factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
    }?;
    let frame = unsafe { decoder.GetFrame(0) }?;

    let mut width = 0;
    let mut height = 0;
    unsafe { frame.GetSize(&mut width, &mut height) }?;
    validate_dimensions(width, height)?;

    let stride = width.checked_mul(4).context("image row is too wide")?;
    let byte_len = usize::try_from(stride)
        .ok()
        .and_then(|row| row.checked_mul(height as usize))
        .context("decoded image allocation overflow")?;
    let mut pixels = vec![0_u8; byte_len];

    let converter = unsafe { factory.CreateFormatConverter() }?;
    unsafe {
        converter.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppRGBA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        converter.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
    }

    let image = RgbaImage::from_raw(width, height, pixels)
        .context("Windows image decoder returned an invalid pixel buffer")?;
    if let Some(rgb) = opaque_rgb(&image) {
        let rgb_image = image::RgbImage::from_raw(width, height, rgb)
            .context("Windows image decoder returned an invalid RGB buffer")?;
        return Ok(DynamicImage::ImageRgb8(rgb_image));
    }
    Ok(DynamicImage::ImageRgba8(image))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    #[test]
    fn common_decoder_and_wic_jpeg_round_trip() {
        let source = RgbaImage::from_pixel(4, 3, image::Rgba([200, 40, 20, 255]));
        let jpeg = encode_jpeg_rgba(source.as_raw(), 4, 3, 90).unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]));
        assert_eq!(dimensions_from_memory(&jpeg).unwrap(), (4, 3));
        let decoded = load_from_memory(&jpeg).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (4, 3));
        assert!(!decoded.color().has_alpha());
        let px = decoded.to_rgb8().get_pixel(1, 1).0;
        assert!(
            px[0] > 170 && px[1] < 80 && px[2] < 60,
            "unexpected RGB: {px:?}"
        );
    }

    #[test]
    fn native_decoder_covers_uncommon_still_formats() {
        let gif = base64::engine::general_purpose::STANDARD
            .decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==")
            .unwrap();
        let decoded = load_from_memory(&gif).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (1, 1));
    }

    #[test]
    fn oversized_encoded_input_is_rejected_before_decode() {
        let bytes = vec![0_u8; MAX_ENCODED_BYTES + 1];
        assert!(load_from_memory(&bytes).is_err());
    }
}
