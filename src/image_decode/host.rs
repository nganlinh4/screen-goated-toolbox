//! Image files, PNG and clipboard formats, which only the host uses.

use std::path::Path;

use image::ImageEncoder as _;
use windows::Win32::Foundation::GENERIC_READ;
use windows::core::HSTRING;

use super::*;

/// Read image dimensions from a file path without decoding pixels.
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
    let png = encode_png(&rgba)?;
    Ok((rgba, png))
}

/// Encode pixels as PNG for model uploads, the clipboard and history. For screen
/// captures this setting is over twice as fast as the codec's default, and its
/// files are about half the size.
pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    write_png(image, &mut png)?;
    Ok(png)
}

pub fn write_png(image: &RgbaImage, writer: &mut dyn std::io::Write) -> Result<()> {
    use image::ExtendedColorType::{Rgb8, Rgba8};
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};

    let encoder = PngEncoder::new_with_quality(writer, CompressionType::Level(2), FilterType::Sub);
    let (width, height) = image.dimensions();
    match opaque_rgb(image) {
        Some(rgb) => encoder.write_image(&rgb, width, height, Rgb8)?,
        None => encoder.write_image(image.as_raw(), width, height, Rgba8)?,
    }
    Ok(())
}

/// Whether these bytes are a PNG that holds 8-bit colour pixels and nothing else,
/// such as text or location metadata.
pub fn is_plain_png(bytes: &[u8]) -> bool {
    let Some(mut chunks) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return false;
    };
    while let Some((head, rest)) = chunks.split_first_chunk::<8>() {
        let [a, b, c, d, kind @ ..] = *head;
        let Some(end) = (u32::from_be_bytes([a, b, c, d]) as usize).checked_add(4) else {
            return false;
        };
        let Some(chunk) = rest.get(..end) else {
            return false;
        };
        match &kind {
            b"IHDR" if matches!(chunk.get(8..10), Some([8, 2 | 6])) => {}
            b"IDAT" => {}
            b"IEND" => return rest.len() == end,
            _ => return false,
        }
        chunks = &rest[end..];
    }
    false
}

/// Plan a 24-bit CF_DIB for a zero-initialized destination. Return the required
/// byte count and a one-shot writer so the caller owns the only allocation.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_png_keeps_every_pixel_and_drops_only_unused_alpha() {
        let opaque = RgbaImage::from_fn(37, 21, |x, y| {
            image::Rgba([(x * 7) as u8, (y * 11) as u8, (x * y) as u8, 255])
        });
        let mut faded = opaque.clone();
        faded.get_pixel_mut(5, 6).0[3] = 40;
        for (source, has_alpha) in [(opaque, false), (faded, true)] {
            let png = encode_png(&source).unwrap();
            assert!(is_plain_png(&png));
            let decoded = load_from_memory(&png).unwrap();
            assert_eq!(decoded.color().has_alpha(), has_alpha);
            assert_eq!(decoded.to_rgba8(), source);
        }
    }

    #[test]
    fn a_png_with_metadata_other_depths_or_damage_is_not_plain() {
        let png = encode_png(&RgbaImage::from_pixel(3, 3, image::Rgba([1, 2, 3, 255]))).unwrap();
        let header = 8 + 8 + 13 + 4;
        let mut noted = png.clone();
        noted.splice(header..header, *b"\0\0\0\x03tEXta\0bcrc!");
        let mut gray = Vec::new();
        image::codecs::png::PngEncoder::new(&mut gray)
            .write_image(&[9; 9], 3, 3, image::ExtendedColorType::L8)
            .unwrap();
        let trailing = [png.as_slice(), b"x"].concat();
        for bytes in [
            &noted,
            &gray,
            &trailing,
            &png[..png.len() - 5],
            b"\xff\xd8\xff",
        ] {
            assert!(!is_plain_png(bytes));
        }
    }
}
