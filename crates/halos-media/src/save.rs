//! Writing pictures: PNG, JPEG, WebP and BMP files.

use std::path::Path;

use image::ExtendedColorType::{Rgb8, Rgba8};
use image::ImageEncoder as _;

/// File endings [`picture`] can write.
pub const FORMATS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "bmp"];

/// Writes a picture (straight RGBA8, `w`×`h`) in the format its file ending says. JPEG and
/// BMP have no transparency: see-through parts become white. `quality` (1-100) is for JPEG;
/// PNG and WebP keep every pixel exactly.
pub fn picture(path: &Path, rgba: &[u8], w: u32, h: u32, quality: u8) -> Result<(), String> {
    if w == 0 || h == 0 || rgba.len() != w as usize * h as usize * 4 {
        return Err("the picture has no pixels".into());
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut out = Vec::new();
    let solid = || -> Vec<u8> {
        rgba.chunks_exact(4)
            .flat_map(|p| {
                let a = p[3] as u32;
                [p[0], p[1], p[2]].map(|c| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8)
            })
            .collect()
    };
    match ext.as_str() {
        "png" => image::codecs::png::PngEncoder::new(&mut out).write_image(rgba, w, h, Rgba8),
        "jpg" | "jpeg" => {
            if w.max(h) > 65535 {
                return Err("a JPEG is at most 65535 px on each side".into());
            }
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).write_image(&solid(), w, h, Rgb8)
        }
        "webp" => {
            if w.max(h) > 16383 {
                return Err("a WebP is at most 16383 px on each side".into());
            }
            image::codecs::webp::WebPEncoder::new_lossless(&mut out).write_image(rgba, w, h, Rgba8)
        }
        "bmp" => image::codecs::bmp::BmpEncoder::new(&mut out).write_image(&solid(), w, h, Rgb8),
        _ => return Err(format!("can't write .{ext} pictures: use png, jpg, webp or bmp")),
    }
    .map_err(|e| format!("can't make the picture: {e}"))?;
    std::fs::write(path, out).map_err(|e| format!("can't save {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_come_back_as_they_were_saved() {
        let dir = halos_scratch::dir().join(format!("halos-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let px = [255, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 255, 0, 0, 0, 0];
        for (ext, clear) in [("png", 0), ("webp", 0), ("bmp", 255)] {
            let p = dir.join(format!("a.{ext}"));
            picture(&p, &px, 2, 2, 90).unwrap();
            let img = crate::decode::load_image(&p.to_string_lossy()).unwrap();
            assert_eq!((img.dimensions(), &img.as_raw()[..12], img.as_raw()[15]), ((2, 2), &px[..12], clear), "{ext}");
        }
        let gray: Vec<u8> = (0..16 * 16).flat_map(|_| [90, 90, 90, 255]).collect();
        let p = dir.join("a.jpg");
        picture(&p, &gray, 16, 16, 90).unwrap();
        assert!(crate::decode::load_image(&p.to_string_lossy()).unwrap().get_pixel(8, 8).0[0].abs_diff(90) < 4);
        assert!(picture(&dir.join("a.txt"), &px, 2, 2, 90).is_err() && picture(&p, &px, 3, 2, 90).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
