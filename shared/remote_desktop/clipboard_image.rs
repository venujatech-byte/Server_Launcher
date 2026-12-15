use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageSendEpoch(u64);

/// One writer (the viewer) advertises admission to clipboard sampling and
/// RDP workers. Re-enabling never revives an offer from an older epoch.
#[derive(Default)]
pub(crate) struct ImageSendGate(AtomicU64);

impl ImageSendGate {
    pub(crate) fn set_enabled(&self, enabled: bool) -> bool {
        self.0.fetch_update(Ordering::AcqRel, Ordering::Acquire, |previous| {
            ((previous % 2 == 1) != enabled).then(|| previous.wrapping_add(1))
        }).is_ok()
    }

    pub(crate) fn new_session(&self) {
        // Retire outstanding offers without changing the low permission bit.
        self.0.fetch_add(2, Ordering::AcqRel);
    }

    pub(crate) fn enabled_epoch(&self) -> Option<ImageSendEpoch> {
        let value = self.0.load(Ordering::Acquire);
        (value % 2 == 1).then_some(ImageSendEpoch(value))
    }

    pub(crate) fn accepts(&self, epoch: ImageSendEpoch) -> bool {
        self.enabled_epoch() == Some(epoch)
    }
}

/// Keep the last clipboard sample's origin. A local sample can be freshly
/// taken after a toggle; a remote write must not be echoed in any epoch.
#[derive(Clone, Copy)]
pub(crate) enum ImageSample {
    Local(u64, ImageSendEpoch),
    Remote(u64),
}

impl ImageSample {
    pub(crate) fn fingerprint(self) -> u64 {
        match self {
            Self::Local(value, _) | Self::Remote(value) => value,
        }
    }

    pub(crate) fn duplicates(self, fingerprint: u64, epoch: ImageSendEpoch) -> bool {
        self.fingerprint() == fingerprint && match self {
            Self::Local(_, previous) => previous == epoch,
            Self::Remote(_) => true,
        }
    }
}

#[cfg(test)]
#[test]
fn local_samples_retire_across_toggle_but_remote_writes_stay_suppressed() {
    let gate = ImageSendGate::default();
    gate.set_enabled(true);
    let before = gate.enabled_epoch().unwrap();
    let local = ImageSample::Local(11, before);
    let remote = ImageSample::Remote(11);
    assert!(local.duplicates(11, before));
    assert!(remote.duplicates(11, before));

    gate.new_session();
    let next = gate.enabled_epoch().unwrap();
    assert!(!gate.accepts(before));
    assert!(!local.duplicates(11, next));
    assert!(remote.duplicates(11, next));

    gate.set_enabled(false);
    gate.new_session();
    assert!(gate.enabled_epoch().is_none());
    gate.set_enabled(true);
    let after = gate.enabled_epoch().unwrap();
    assert_ne!(before, after);
    assert!(!local.duplicates(11, after));
    assert!(remote.duplicates(11, after));
    assert!(!remote.duplicates(29, after));
    assert_eq!(local.fingerprint(), remote.fingerprint());
}

const MAX_SIDE: usize = 8192;
pub(crate) const MAX_BYTES: usize = 64 * 1024 * 1024;
const V5_HEADER_SIZE: usize = 124;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClipboardImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub(crate) fn encode_dibv5_with_limit(
    image: &ClipboardImage,
    max_bytes: usize,
) -> Result<Vec<u8>, &'static str> {
    let max_bytes = max_bytes.min(MAX_BYTES);
    validate_image(image.width, image.height, image.rgba.len(), max_bytes)?;
    let pixels_len = image.rgba.len();
    let mut dib = vec![0; V5_HEADER_SIZE + pixels_len];
    dib[0..4].copy_from_slice(&(V5_HEADER_SIZE as u32).to_le_bytes());
    dib[4..8].copy_from_slice(&(image.width as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(-(image.height as i32)).to_le_bytes());
    dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
    dib[14..16].copy_from_slice(&32_u16.to_le_bytes());
    dib[16..20].copy_from_slice(&3_u32.to_le_bytes());
    dib[20..24].copy_from_slice(&(pixels_len as u32).to_le_bytes());
    dib[40..44].copy_from_slice(&0x00ff_0000_u32.to_le_bytes());
    dib[44..48].copy_from_slice(&0x0000_ff00_u32.to_le_bytes());
    dib[48..52].copy_from_slice(&0x0000_00ff_u32.to_le_bytes());
    dib[52..56].copy_from_slice(&0xff00_0000_u32.to_le_bytes());
    dib[56..60].copy_from_slice(&0x7352_4742_u32.to_le_bytes());
    dib[108..112].copy_from_slice(&4_u32.to_le_bytes());
    for (rgba, bgra) in image
        .rgba
        .chunks_exact(4)
        .zip(dib[V5_HEADER_SIZE..].chunks_exact_mut(4))
    {
        bgra.copy_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
    }
    Ok(dib)
}

pub(crate) fn encode_dib_with_limit(
    image: &ClipboardImage,
    max_bytes: usize,
) -> Result<Vec<u8>, &'static str> {
    validate_image(image.width, image.height, image.rgba.len(), max_bytes.min(MAX_BYTES))?;
    const HEADER_SIZE: usize = 40;
    let stride = (image.width * 3).next_multiple_of(4);
    let size = stride * image.height;
    let mut dib = vec![0; HEADER_SIZE + size];
    dib[0..4].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
    dib[4..8].copy_from_slice(&(image.width as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(image.height as i32).to_le_bytes());
    dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
    dib[14..16].copy_from_slice(&24_u16.to_le_bytes());
    dib[20..24].copy_from_slice(&(size as u32).to_le_bytes());
    for (rgba_row, bgr_row) in image.rgba.chunks_exact(image.width * 4).rev()
        .zip(dib[HEADER_SIZE..].chunks_exact_mut(stride))
    {
        for (rgba, bgr) in rgba_row.chunks_exact(4).zip(bgr_row.chunks_exact_mut(3)) {
            bgr.copy_from_slice(&[rgba[2], rgba[1], rgba[0]]);
        }
    }
    Ok(dib)
}

pub(crate) fn decode_dib_with_limit(
    dib: &[u8],
    max_bytes: usize,
) -> Result<ClipboardImage, &'static str> {
    let max_bytes = max_bytes.min(MAX_BYTES);
    if dib.len() < 40 || dib.len() > max_bytes {
        return Err("The remote clipboard image exceeds the supported size.");
    }
    let header = read_u32(dib, 0)? as usize;
    if !matches!(header, 40 | 52 | 56 | 108 | 124) || header > dib.len() {
        return Err("The remote clipboard image has an invalid DIB header.");
    }
    let width = read_i32(dib, 4)?;
    let signed_height = read_i32(dib, 8)?;
    if width <= 0 || signed_height == 0 || signed_height == i32::MIN {
        return Err("The remote clipboard image dimensions are invalid.");
    }
    let width = width as usize;
    let height = signed_height.unsigned_abs() as usize;
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err("The remote clipboard image dimensions exceed the limit.");
    }
    let bit_count = read_u16(dib, 14)?;
    let compression = read_u32(dib, 16)?;
    if read_u16(dib, 12)? != 1 || !matches!(bit_count, 16 | 24 | 32) || !matches!(compression, 0 | 3) {
        return Err("The remote clipboard image format is unsupported.");
    }
    let area = width
        .checked_mul(height)
        .filter(|area| area.saturating_mul(4) <= max_bytes)
        .ok_or("The remote clipboard image dimensions exceed the limit.")?;
    let byte_count = area
        .checked_mul(4)
        .ok_or("The remote clipboard image is too large.")?;
    // Uncompressed 16-bit Windows DIBs use RGB555.
    let mut masks = if bit_count == 16 { [0x7c00, 0x03e0, 0x001f, 0] } else { [0; 4] };
    let mut data_offset = header;
    if compression == 3 {
        if header >= 52 {
            for (index, mask) in masks[..3].iter_mut().enumerate() {
                *mask = read_u32(dib, 40 + index * 4)?;
            }
            if header >= 56 {
                masks[3] = read_u32(dib, 52)?;
            }
        } else {
            if dib.len() < header + 12 {
                return Err("The remote clipboard image color masks are incomplete.");
            }
            for (index, mask) in masks[..3].iter_mut().enumerate() {
                *mask = read_u32(dib, header + index * 4)?;
            }
            data_offset += 12;
        }
        if masks[..3].contains(&0) {
            return Err("The remote clipboard image color masks are invalid.");
        }
        let valid_bits = u32::MAX >> (32 - bit_count);
        if masks.iter().any(|mask| mask & !valid_bits != 0)
            || masks[0] & masks[1] != 0
            || masks[0] & masks[2] != 0
            || masks[1] & masks[2] != 0
            || masks[3] & (masks[0] | masks[1] | masks[2]) != 0
        {
            return Err("The remote clipboard image color masks are invalid.");
        }
    }
    let bits_per_pixel = usize::from(bit_count);
    let row_bytes = width
        .checked_mul(bits_per_pixel)
        .and_then(|bits| bits.checked_add(31))
        .map(|bits| (bits / 32) * 4)
        .ok_or("The remote clipboard image row is too large.")?;
    let source_len = row_bytes
        .checked_mul(height)
        .and_then(|size| data_offset.checked_add(size))
        .filter(|end| *end <= dib.len())
        .ok_or("The remote clipboard image data is incomplete.")?;
    if source_len > max_bytes {
        return Err("The remote clipboard image exceeds the supported size.");
    }
    let mut rgba = vec![0; byte_count];
    for row in 0..height {
        let source_y = if signed_height < 0 {
            row
        } else {
            height - row - 1
        };
        let source_row = data_offset + source_y * row_bytes;
        for x in 0..width {
            let source = source_row + x * (bits_per_pixel / 8);
            let pixel = if bit_count == 16 {
                u32::from(read_u16(dib, source)?)
            } else if bit_count == 24 {
                u32::from(dib[source])
                    | (u32::from(dib[source + 1]) << 8)
                    | (u32::from(dib[source + 2]) << 16)
            } else {
                u32::from_le_bytes(dib[source..source + 4].try_into().unwrap())
            };
            let channels = if compression == 3 || bit_count == 16 {
                [
                    extract_channel(pixel, masks[0])?,
                    extract_channel(pixel, masks[1])?,
                    extract_channel(pixel, masks[2])?,
                    if masks[3] == 0 {
                        255
                    } else {
                        extract_channel(pixel, masks[3])?
                    },
                ]
            } else {
                [dib[source + 2], dib[source + 1], dib[source], 255]
            };
            let target = (row * width + x) * 4;
            rgba[target..target + 4].copy_from_slice(&channels);
        }
    }
    Ok(ClipboardImage {
        width,
        height,
        rgba,
    })
}

pub(super) fn photo_format(path: &std::path::Path) -> Option<image::ImageFormat> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some(image::ImageFormat::Png),
        "jpg" | "jpeg" => Some(image::ImageFormat::Jpeg),
        _ => None,
    }
}

pub(super) fn decode_photo(
    bytes: &[u8], format: image::ImageFormat, limit: usize,
) -> Result<ClipboardImage, String> {
    let make_reader = || image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let (width, height) = make_reader().into_dimensions().map_err(|error| error.to_string())?;
    let (width, height) = (width as usize, height as usize);
    let raw_len = width.checked_mul(height).and_then(|size| size.checked_mul(4))
        .ok_or("The clipboard image dimensions exceed the limit.")?;
    validate_image(width, height, raw_len, limit)?;
    let mut reader = make_reader();
    let mut limits = image::Limits::default();
    limits.max_alloc = Some((limit * 2) as u64);
    reader.limits(limits);
    let rgba = reader.decode().map_err(|error| error.to_string())?.into_rgba8().into_raw();
    Ok(ClipboardImage { width, height, rgba })
}

pub(crate) fn validate_image(
    width: usize,
    height: usize,
    byte_count: usize,
    max_bytes: usize,
) -> Result<(), &'static str> {
    if width == 0 || height == 0 {
        return Err("The clipboard image dimensions are invalid.");
    }
    let expected = width
        .checked_mul(height)
        .filter(|area| {
            width <= MAX_SIDE && height <= MAX_SIDE && area.saturating_mul(4) <= max_bytes
        })
        .and_then(|area| area.checked_mul(4))
        .ok_or("The clipboard image dimensions exceed the limit.")?;
    if byte_count != expected {
        return Err("The clipboard image pixel data is invalid.");
    }
    if V5_HEADER_SIZE + byte_count > max_bytes {
        return Err("The clipboard image exceeds the configured size limit.");
    }
    Ok(())
}

fn extract_channel(pixel: u32, mask: u32) -> Result<u8, &'static str> {
    let shift = mask.trailing_zeros();
    let maximum = mask >> shift;
    if maximum == 0 || maximum & maximum.wrapping_add(1) != 0 {
        return Err("The remote clipboard image has an unsupported color mask.");
    }
    let value = (pixel & mask) >> shift;
    Ok(((u64::from(value) * 255 + u64::from(maximum) / 2) / u64::from(maximum)) as u8)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, &'static str> {
    let bytes = bytes
        .get(offset..offset + 2)
        .ok_or("The remote clipboard image header is incomplete.")?;
    Ok(u16::from_le_bytes(bytes.try_into().unwrap()))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, &'static str> {
    let bytes = bytes
        .get(offset..offset + 4)
        .ok_or("The remote clipboard image header is incomplete.")?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
}

fn read_i32(bytes: &[u8], offset: usize) -> Result<i32, &'static str> {
    let bytes = bytes
        .get(offset..offset + 4)
        .ok_or("The remote clipboard image header is incomplete.")?;
    Ok(i32::from_le_bytes(bytes.try_into().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_uncompressed_rgb555_with_aligned_rows() {
        let mut dib = vec![0; 44];
        dib[0..4].copy_from_slice(&40_u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1_i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1_i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
        dib[14..16].copy_from_slice(&16_u16.to_le_bytes());
        dib[40..42].copy_from_slice(&0x03e0_u16.to_le_bytes());
        assert_eq!(decode_dib_with_limit(&dib, MAX_BYTES).unwrap().rgba, [0, 255, 0, 255]);
    }

    #[test]
    fn v5_round_trip_preserves_rgba_pixels() {
        let image = ClipboardImage {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 20, 240, 128],
        };
        let dib = encode_dibv5_with_limit(&image, MAX_BYTES).unwrap();
        assert_eq!(decode_dib_with_limit(&dib, MAX_BYTES).unwrap(), image);
    }

    #[test]
    fn decodes_bottom_up_24_bit_dib_rows() {
        let mut dib = vec![0; 40 + 8];
        dib[0..4].copy_from_slice(&40_u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1_i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2_i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24_u16.to_le_bytes());
        dib[40..44].copy_from_slice(&[0, 0, 255, 0]);
        dib[44..48].copy_from_slice(&[255, 0, 0, 0]);
        let image = decode_dib_with_limit(&dib, MAX_BYTES).unwrap();
        assert_eq!(image.rgba, [0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn rejects_oversized_and_truncated_dibs() {
        assert!(decode_dib_with_limit(&vec![0; MAX_BYTES + 1], MAX_BYTES).is_err());
        assert!(decode_dib_with_limit(&[0; 40], MAX_BYTES).is_err());
    }

    #[test]
    fn applies_the_configured_limit_to_encode_and_decode() {
        let image = ClipboardImage {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        };
        assert!(encode_dibv5_with_limit(&image, 127).is_err());
        let encoded = encode_dibv5_with_limit(&image, 128).unwrap();
        assert!(decode_dib_with_limit(&encoded, 127).is_err());
        assert_eq!(decode_dib_with_limit(&encoded, 128).unwrap(), image);
    }

    #[test]
    fn rejects_oversized_rgba_dimensions_before_encoding() {
        assert!(validate_image(MAX_SIDE + 1, 1, (MAX_SIDE + 1) * 4, MAX_BYTES).is_err());
    }

    #[test]
    fn rejects_overlapping_bitfield_masks() {
        let mut dib = encode_dibv5_with_limit(
            &ClipboardImage {
                width: 1,
                height: 1,
                rgba: vec![1, 2, 3, 255],
            },
            MAX_BYTES,
        )
        .unwrap();
        dib[44..48].copy_from_slice(&0x00ff_0000_u32.to_le_bytes());
        assert!(decode_dib_with_limit(&dib, MAX_BYTES).is_err());
    }
}

pub(super) fn is_image_file(path: &std::path::Path) -> bool {
    path.extension().and_then(std::ffi::OsStr::to_str).is_some_and(|extension| {
        matches!(extension.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tiff" | "tif" | "ico" | "avif" | "svg" | "heic")
    })
}

#[test]
fn image_only_offers_are_recognized_without_opening_files() {
    use std::path::Path;
    assert!(is_image_file(Path::new("Screenshot.PNG")));
    assert!(!is_image_file(Path::new("Screenshot.png.zip")));
}
