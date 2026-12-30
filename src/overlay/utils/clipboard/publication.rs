//! Prepare clipboard images without holding the system clipboard or a request lock.
use super::{ClipboardOwner, GlobalBlock, mark_for_history, settled_sequence};
use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::DataExchange::{EmptyClipboard, RegisterClipboardFormatW};
use windows::core::w;

pub(crate) struct PreparedImage {
    dib: GlobalBlock,
    png: Option<GlobalBlock>,
}

impl PreparedImage {
    pub(crate) fn new(bytes: &[u8]) -> Result<Self> {
        let dib = bitmap(crate::image_decode::load_from_memory(bytes)?)?;
        // The broadly supported bitmap is required. Keep the original PNG as
        // an additional format when available, including its alpha channel.
        let png = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            GlobalBlock::copy(bytes)
        } else {
            None
        };
        Ok(Self { dib, png })
    }

    pub(crate) fn publish(self, hwnd: HWND) -> Result<u32> {
        let owner = ClipboardOwner::new(hwnd)?;
        let clipboard = crate::win_raii::ClipboardGuard::open_with_retry(
            Some(owner.hwnd),
            5,
            std::time::Duration::from_millis(10),
        )
        .context("clipboard remained locked")?;
        unsafe { EmptyClipboard() }.context("clipboard could not be cleared")?;
        const CF_DIB: u32 = 8;
        ensure!(
            self.dib.publish(CF_DIB),
            "clipboard bitmap publication failed"
        );
        if let Some(png) = self.png {
            let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
            if format != 0 {
                png.publish(format);
            }
        }
        mark_for_history();
        ensure!(clipboard.close(), "clipboard could not be closed");
        settled_sequence(true, owner).context("clipboard sequence unavailable")
    }
}

fn bitmap(image: image::DynamicImage) -> Result<GlobalBlock> {
    let (size, fill) = crate::image_decode::prepare_dib_rgb24(image)?;
    GlobalBlock::write(size, fill).context("clipboard bitmap allocation failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(block: &GlobalBlock, len: usize) -> Vec<u8> {
        let lock = unsafe { crate::win_raii::GlobalLockGuard::lock(*block.0) }.unwrap();
        assert!(lock.len() >= len);
        unsafe { std::slice::from_raw_parts(lock.as_ptr().cast::<u8>(), len) }.to_vec()
    }

    #[test]
    fn prepared_rows_are_bottom_up_bgr_with_zero_padding() {
        for width in 1..=9 {
            let rgba = image::RgbaImage::from_fn(width, 3, |x, y| {
                image::Rgba([(x + 1) as u8, (y + 3) as u8, 63, (x * y) as u8])
            });
            let image = image::DynamicImage::ImageRgba8(rgba);
            let rgb = image.to_rgb8();
            for source in [image, rgb.clone().into()] {
                let block = bitmap(source).unwrap();
                let stride = (width as usize * 3).next_multiple_of(4);
                let raw = read(&block, 40 + stride * 3);
                assert_eq!(raw[20..24], (stride as u32 * 3).to_le_bytes());
                for (y, row) in raw[40..].chunks_exact(stride).enumerate() {
                    for (x, bgr) in row[..width as usize * 3]
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .enumerate()
                    {
                        let [r, g, b] = rgb.get_pixel(x as u32, 2 - y as u32).0;
                        assert_eq!(*bgr, [b, g, r]);
                    }
                    assert!(row[width as usize * 3..].iter().all(|&b| b == 0));
                }
                assert_eq!(
                    super::super::dib::decode(&raw).unwrap().dimensions(),
                    (width, 3)
                );
            }
        }
    }

    #[test]
    fn preparation_preserves_original_png_and_requires_valid_pixels() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(5, 3, image::Rgba([123, 45, 130, 67]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let bytes = png.into_inner();
        let prepared = PreparedImage::new(&bytes).unwrap();
        assert_eq!(read(prepared.png.as_ref().unwrap(), bytes.len()), bytes);
        assert!(PreparedImage::new(&bytes[..8]).is_err());
    }
}
