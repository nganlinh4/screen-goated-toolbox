//! Bounded image decoding and encoding backed by PNG + Windows Imaging
//! Component (WIC), eliminating bundled JPEG/WebP/BMP codec crates from the host.

#[cfg(not(feature = "recorder-worker"))]
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
#[cfg(not(feature = "recorder-worker"))]
use image::ImageEncoder as _;
use image::{DynamicImage, RgbaImage};
#[cfg(not(feature = "recorder-worker"))]
use windows::Win32::Foundation::GENERIC_READ;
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
#[cfg(not(feature = "recorder-worker"))]
use windows::core::HSTRING;
use windows::core::{PWSTR, w};

use crate::com_scope::ComScope;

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

/// Read image dimensions from a file path without decoding pixels.
#[cfg(not(feature = "recorder-worker"))]
pub fn dimensions_from_file(path: &Path) -> Result<(u32, u32)> {
    let _com = ComScope::enter(COINIT_MULTITHREADED)?;
    let factory: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }?;
    let decoder = unsafe {
        factory.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )
    }?;
    let frame = unsafe { decoder.GetFrame(0) }?;
    let (mut width, mut height) = (0_u32, 0_u32);
    unsafe { frame.GetSize(&mut width, &mut height) }?;
    Ok((width, height))
}

/// Read and decode an image file with bounded size validation.
#[cfg(not(feature = "recorder-worker"))]
pub fn load_from_file(path: &Path) -> Result<DynamicImage> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_ENCODED_BYTES as u64 {
        bail!("encoded image exceeds the {} byte limit", MAX_ENCODED_BYTES);
    }
    let bytes = std::fs::read(path)?;
    load_from_memory(&bytes)
}

/// Decode for the image-preset pipeline while retaining common PNG/JPEG/WebP bytes.
/// Native-only formats are normalized to PNG once so every downstream stage
/// sees a truthful, universally supported media payload.
#[cfg(not(feature = "recorder-worker"))]
pub fn load_for_pipeline(bytes: Vec<u8>) -> Result<(RgbaImage, Vec<u8>)> {
    if bytes.len() > MAX_ENCODED_BYTES {
        bail!("encoded image exceeds the {} byte limit", MAX_ENCODED_BYTES);
    }
    let common_format = matches!(
        image::guess_format(&bytes),
        Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
    );
    let image = load_from_memory(&bytes)?;
    let rgba = image.into_rgba8();
    if common_format {
        return Ok((rgba, bytes));
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok((rgba, png))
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

/// Plan a 24-bit CF_DIB for a zero-initialized destination. Return the required
/// byte count and a one-shot writer so the caller owns the only allocation.
#[cfg(not(feature = "recorder-worker"))]
pub(crate) fn prepare_dib_rgb24(image: DynamicImage) -> Result<(usize, impl FnOnce(&mut [u8]))> {
    const HEADER: usize = 40;
    let (width, height) = (image.width(), image.height());
    validate_dimensions(width, height)?;
    let stride = (width as usize * 3).next_multiple_of(4);
    let image_size = stride * height as usize;
    let size = HEADER + image_size;
    // Consume the decoder's RGB or RGBA allocation without an extra RGB copy.
    let (pixels, channels) = match image {
        DynamicImage::ImageRgba8(rgba) => (rgba.into_raw(), 4),
        other => (other.into_rgb8().into_raw(), 3),
    };

    Ok((size, move |block: &mut [u8]| {
        debug_assert_eq!(block.len(), size);
        let (header, bitmap) = block.split_at_mut(HEADER);
        // Positive height denotes bottom-up rows. Zeroed fields select BI_RGB.
        header[0..4].copy_from_slice(&(HEADER as u32).to_le_bytes());
        header[4..8].copy_from_slice(&width.to_le_bytes());
        header[8..12].copy_from_slice(&height.to_le_bytes());
        header[12..14].copy_from_slice(&1_u16.to_le_bytes());
        header[14..16].copy_from_slice(&24_u16.to_le_bytes());
        header[20..24].copy_from_slice(&(image_size as u32).to_le_bytes());

        let rows = pixels.chunks_exact(width as usize * channels).rev();
        for (src, dst) in rows.zip(bitmap.chunks_exact_mut(stride)) {
            for (pixel, bgr) in src.chunks_exact(channels).zip(dst.as_chunks_mut::<3>().0) {
                *bgr = [pixel[2], pixel[1], pixel[0]];
            }
        }
    }))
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
    if image
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .all(|px| px[3] == 255)
    {
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for px in image.as_raw().as_chunks::<4>().0 {
            rgb.extend_from_slice(&px[..3]);
        }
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
