//! On-demand local OCR. Only decoded pixels reach the recognition engine.
use std::{io::Read, path::Path};

pub(crate) fn recognize(path: &Path) -> Result<String, &'static str> {
    const LIMIT: u64 = 32 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| "Could not read image")?;
    if bytes.len() as u64 > LIMIT {
        return Err("Image too large for text recognition");
    }
    let image = crate::bounded_image::decode_photo(&bytes).map_err(|_| "Could not read image")?;
    drop(bytes);
    let text = run(image)?;
    let text = text.trim();
    if text.is_empty() {
        return Err("No text found in image");
    }
    Ok(text.to_owned())
}

fn fit(image: image::DynamicImage, limit: u32) -> image::GrayImage {
    if image.width().max(image.height()) > limit {
        image.thumbnail(limit, limit).into_luma8()
    } else {
        image.into_luma8()
    }
}

#[cfg(windows)]
fn run(image: image::DynamicImage) -> Result<String, &'static str> {
    use windows::Media::Ocr::OcrEngine;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: paired with a successful RoInitialize on this blocking thread.
            unsafe { RoUninitialize() }
        }
    }
    // SAFETY: no WinRT objects escape this synchronous scope.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| "Windows OCR unavailable")?;
    let _apartment = Apartment;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| "Install an OCR language in Windows Settings")?;
    let limit = OcrEngine::MaxImageDimension().map_err(|_| "Windows OCR unavailable")?;
    recognize_pixels(&engine, &fit(image, limit.min(4096))).map_err(|_| "Could not recognize text")
}

#[cfg(windows)]
fn recognize_pixels(
    engine: &windows::Media::Ocr::OcrEngine,
    pixels: &image::GrayImage,
) -> windows::core::Result<String> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Storage::Streams::DataWriter;

    let writer = DataWriter::new()?;
    writer.WriteBytes(pixels.as_raw())?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Gray8,
        pixels.width() as i32,
        pixels.height() as i32,
    )?;
    let lines = engine.RecognizeAsync(&bitmap)?.join()?.Lines()?;
    let mut text = Vec::new();
    for i in 0..lines.Size()? {
        text.push(lines.GetAt(i)?.Text()?.to_string());
    }
    Ok(text.join("\n"))
}

#[cfg(not(windows))]
fn run(image: image::DynamicImage) -> Result<String, &'static str> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    const FAILED: &str = "Could not recognize text";
    let mut png = std::io::Cursor::new(Vec::new());
    fit(image, 4096)
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|_| FAILED)?;
    let mut child = Command::new("tesseract")
        .args(["stdin", "stdout"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Install Tesseract to copy text from images")?;
    let written = child.stdin.take().unwrap().write_all(png.get_ref());
    let output = child.wait_with_output().map_err(|_| FAILED)?;
    if written.is_err() || !output.status.success() {
        return Err(FAILED);
    }
    String::from_utf8(output.stdout).map_err(|_| FAILED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocr_preserves_aspect_ratio_and_does_not_enlarge() {
        let image = image::DynamicImage::new_rgb8(61, 122);
        assert_eq!(fit(image.clone(), 100).dimensions(), (50, 100));
        assert_eq!(fit(image, 512).dimensions(), (61, 122));
    }
}
