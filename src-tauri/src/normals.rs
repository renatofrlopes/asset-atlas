//! Converting a normal map between DirectX and OpenGL style by inverting its green channel.
use image::{DynamicImage, ImageFormat};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum FlipError {
    /// Not a PNG, JPG or EXR file.
    #[error("unsupported image format")]
    Unsupported,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Image(String),
}

fn format_of(p: &Path) -> Option<ImageFormat> {
    let ext = p.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "exr" => Some(ImageFormat::OpenExr),
        _ => None,
    }
}

/// Inverts the green channel in place, keeping the image's bit depth.
fn invert_green(img: &mut DynamicImage) -> Result<(), FlipError> {
    match img {
        DynamicImage::ImageRgb8(b) => b.pixels_mut().for_each(|p| p[1] = 255 - p[1]),
        DynamicImage::ImageRgba8(b) => b.pixels_mut().for_each(|p| p[1] = 255 - p[1]),
        DynamicImage::ImageRgb16(b) => b.pixels_mut().for_each(|p| p[1] = 65535 - p[1]),
        DynamicImage::ImageRgba16(b) => b.pixels_mut().for_each(|p| p[1] = 65535 - p[1]),
        DynamicImage::ImageRgb32F(b) => b.pixels_mut().for_each(|p| p[1] = 1.0 - p[1]),
        DynamicImage::ImageRgba32F(b) => b.pixels_mut().for_each(|p| p[1] = 1.0 - p[1]),
        _ => return Err(FlipError::Image("not a colour image".into())),
    }
    Ok(())
}

/// Writes `src` to `dst` with the green channel inverted (DirectX <-> OpenGL normal map).
/// The output format follows `dst`'s extension; a JPEG output uses quality 95.
/// Written through `dst.part`, which is removed on failure.
pub fn flip_green(src: &Path, dst: &Path) -> Result<(), FlipError> {
    let (Some(_), Some(out_fmt)) = (format_of(src), format_of(dst)) else {
        return Err(FlipError::Unsupported);
    };
    let mut img = image::open(src).map_err(|e| FlipError::Image(e.to_string()))?;
    invert_green(&mut img)?;
    let mut part = dst.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let write = || -> Result<(), FlipError> {
        let mut w = std::io::BufWriter::new(std::fs::File::create(&part)?);
        let res = if out_fmt == ImageFormat::Jpeg {
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, 95);
            img.to_rgb8().write_with_encoder(enc)
        } else {
            img.write_to(&mut w, out_fmt)
        };
        res.map_err(|e| FlipError::Image(e.to_string()))?;
        std::io::Write::flush(&mut w)?;
        Ok(())
    };
    match write() {
        Ok(()) => Ok(std::fs::rename(&part, dst)?),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageBuffer, Rgb, Rgba};

    fn dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn flip_png8() {
        let d = dir();
        let (s, t) = (d.path().join("a.png"), d.path().join("b.png"));
        ImageBuffer::from_pixel(2, 2, Rgba([10u8, 20, 30, 40]))
            .save(&s)
            .unwrap();
        flip_green(&s, &t).unwrap();
        let img = image::open(&t).unwrap();
        assert_eq!(
            img.as_rgba8().unwrap().get_pixel(1, 1),
            &Rgba([10, 235, 30, 40])
        );
        assert!(!d.path().join("b.png.part").exists());
    }

    #[test]
    fn flip_png16_keeps_depth() {
        let d = dir();
        let (s, t) = (d.path().join("a.png"), d.path().join("b.png"));
        ImageBuffer::from_pixel(2, 2, Rgb([1000u16, 2000, 3000]))
            .save(&s)
            .unwrap();
        flip_green(&s, &t).unwrap();
        let img = image::open(&t).unwrap();
        assert_eq!(
            img.as_rgb16().unwrap().get_pixel(0, 0),
            &Rgb([1000, 63535, 3000])
        );
    }

    #[test]
    fn flip_jpg_to_png() {
        let d = dir();
        let (s, t) = (d.path().join("a.jpg"), d.path().join("b.png"));
        DynamicImage::ImageRgb8(ImageBuffer::from_pixel(4, 4, Rgb([128u8, 64, 200])))
            .save(&s)
            .unwrap();
        flip_green(&s, &t).unwrap();
        let px = *image::open(&t).unwrap().to_rgb8().get_pixel(2, 2);
        assert!((px[1] as i32 - 191).abs() <= 3, "{px:?}");
        assert_eq!(
            image::ImageFormat::from_path(&t).unwrap(),
            image::ImageFormat::Png
        );
    }

    #[test]
    fn flip_jpg_keeping_jpg() {
        let d = dir();
        let (s, t) = (d.path().join("a.jpg"), d.path().join("b.jpg"));
        DynamicImage::ImageRgb8(ImageBuffer::from_pixel(4, 4, Rgb([128u8, 64, 200])))
            .save(&s)
            .unwrap();
        flip_green(&s, &t).unwrap();
        let px = *image::open(&t).unwrap().to_rgb8().get_pixel(2, 2);
        assert!((px[1] as i32 - 191).abs() <= 4, "{px:?}");
    }

    #[test]
    fn flip_exr() {
        let d = dir();
        let (s, t) = (d.path().join("a.exr"), d.path().join("b.exr"));
        DynamicImage::ImageRgb32F(ImageBuffer::from_pixel(2, 2, Rgb([0.5f32, 0.25, 1.0])))
            .save(&s)
            .unwrap();
        flip_green(&s, &t).unwrap();
        let img = image::open(&t).unwrap().to_rgb32f();
        let px = img.get_pixel(0, 0);
        assert!(
            (px[1] - 0.75).abs() < 1e-6 && px[0] == 0.5 && px[2] == 1.0,
            "{px:?}"
        );
    }

    #[test]
    fn unsupported_ext() {
        let d = dir();
        let s = d.path().join("a.tga");
        std::fs::write(&s, b"x").unwrap();
        assert!(matches!(
            flip_green(&s, &d.path().join("b.tga")),
            Err(FlipError::Unsupported)
        ));
    }
}
