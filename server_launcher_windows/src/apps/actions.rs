include!("../../../shared/apps/actions.rs");

pub(super) fn decode_app_icon(bytes: &[u8]) -> Option<eframe::egui::ColorImage> {
    use image::ImageReader;
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    #[cfg(windows)]
    let image = normalize_windows_app_icon(image.into_rgba8())?;
    #[cfg(not(windows))]
    let image = image.thumbnail(32, 32).into_rgba8();
    Some(eframe::egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

#[cfg(windows)]
fn normalize_windows_app_icon(image: image::RgbaImage) -> Option<image::RgbaImage> {
    let (mut left, mut top) = image.dimensions();
    let (mut right, mut bottom) = (0, 0);
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[3] >= 24 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if left >= right || top >= bottom {
        return None;
    }
    let cropped = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
    let icon = image::DynamicImage::ImageRgba8(cropped)
        .resize(30, 30, image::imageops::FilterType::Triangle).into_rgba8();
    let mut square = image::RgbaImage::new(32, 32);
    let x = i64::from((32 - icon.width()) / 2);
    let y = i64::from((32 - icon.height()) / 2);
    image::imageops::replace(&mut square, &icon, x, y);
    Some(square)
}

#[cfg(all(test, windows))]
#[test]
fn windows_app_icons_fill_the_available_space_and_preserve_aspect_ratio() {
    let mut image = image::RgbaImage::new(128, 128);
    assert!(normalize_windows_app_icon(image.clone()).is_none());
    for y in 60..64 {
        for x in 55..63 {
            image.put_pixel(x, y, image::Rgba([0, 128, 255, 255]));
        }
    }
    let normalized = normalize_windows_app_icon(image).unwrap();
    assert_eq!(normalized.dimensions(), (32, 32));
    assert_eq!(normalized.get_pixel(1, 16)[3], 255);
    assert_eq!(normalized.get_pixel(16, 1)[3], 0);
}
