//! Compresses a screen copy with Windows' own encoder. The `image` crate took
//! 235 ms for a picture in a development build, and every answer waits for it.

use anyhow::{Context, Result, ensure};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{PWSTR, w};

use crate::com_scope::ComScope;

/// `pixels` are rows of blue, green, red and an unused byte, top row first.
pub(super) fn encode(pixels: &[u8], width: u32, height: u32, quality: f32) -> Result<Vec<u8>> {
    ensure!(
        !pixels.is_empty() && pixels.len() == width as usize * height as usize * 4,
        "the picture is incomplete"
    );
    let _com = ComScope::enter(COINIT_MULTITHREADED)?;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .context("start the picture encoder")?;
        let stream = CreateStreamOnHGlobal(Default::default(), true)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.context("the encoder gave no frame")?;
        if let Some(options) = &options {
            set_quality(options, quality)?;
        }
        frame.Initialize(options.as_ref())?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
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
        stream.Seek(
            0,
            windows::Win32::System::Com::STREAM_SEEK_END,
            Some(&mut size),
        )?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut jpeg = vec![0; size as usize];
        let mut read = 0;
        stream
            .Read(jpeg.as_mut_ptr().cast(), size as u32, Some(&mut read))
            .ok()?;
        ensure!(u64::from(read) == size, "the picture was cut off");
        Ok(jpeg)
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

    #[test]
    fn colors_and_places_survive() {
        let (width, height) = (64_u32, 32_u32);
        // Left half red, right half blue.
        let pixels: Vec<u8> = (0..width * height)
            .flat_map(|at| {
                if at % width < width / 2 {
                    [0, 0, 255, 0]
                } else {
                    [255, 0, 0, 0]
                }
            })
            .collect();
        let jpeg = encode(&pixels, width, height, 0.8).unwrap();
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
        assert!(encode(&[0; 12], 2, 2, 0.8).is_err());
        assert!(encode(&[], 0, 0, 0.8).is_err());
    }
}
