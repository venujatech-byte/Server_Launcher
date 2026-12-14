fn pull_command(xclip: &str, max_bytes: usize, previous_hash: &str, images: bool, files: bool) -> String {
    let file_limit = super::vnc::CLIPBOARD_LIMIT + 1;
    format!(
        r#"targets=$({xclip} -target TARGETS -out)
case "$targets" in
    *text/uri-list*) file_target=text/uri-list ;;
    *x-special/gnome-copied-files*) file_target=x-special/gnome-copied-files ;;
    *) file_target= ;;
esac
case "$targets" in
    *image/png*) target=image/png ;;
    *image/jpeg*) target=image/jpeg ;;
    *image/bmp*) target=image/bmp ;;
    *image/x-bmp*) target=image/x-bmp ;;
    *) target= ;;
esac
if [ '{files}' = true ] && [ -n "$file_target" ] && {{ [ '{images}' != true ] || [ -z "$target" ]; }}; then
    printf 'files\n'
    {xclip} -target "$file_target" -out | head -c {file_limit}
    exit 0
fi
[ '{images}' = true ] && [ -n "$target" ] || exit 0
if [ -n '{previous_hash}' ] && command -v sha256sum >/dev/null 2>&1; then
    hash=$({xclip} -target "$target" -out | head -c {max_bytes} | sha256sum)
    if [ "${{hash%% *}}" = '{previous_hash}' ]; then
        printf 'unchanged\n'
        exit 0
    fi
fi
{xclip} -target "$target" -out | head -c {max_bytes}"#
    )
}

pub(super) fn encode_png(image: &ClipboardImage, limit: usize, max_png: usize) -> Result<Vec<u8>, String> {
    validate_image(image.width, image.height, image.rgba.len(), limit)?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &image.rgba,
            image.width as u32,
            image.height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| error.to_string())?;
    if png.len() > max_png {
        return Err("The copied image exceeds the configured size limit.".to_owned());
    }
    Ok(png)
}

fn decode_clipboard_image(bytes: &[u8], limit: usize) -> Result<ClipboardImage, String> {
    if bytes.starts_with(b"BM") {
        let dib = bytes.get(14..).ok_or("The copied BMP header is incomplete.")?;
        return super::clipboard_image::decode_dib_with_limit(dib, limit).map_err(str::to_owned);
    }
    let format = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        image::ImageFormat::Jpeg
    } else {
        image::ImageFormat::Png
    };
    super::clipboard_image::decode_photo(bytes, format, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_image_mime_when_files_are_also_offered() {
        let script = pull_command("xclip", 4096, "", true, true);
        assert!(script.contains("image/bmp"));
        assert!(script.contains("[ -z \"$target\" ]"));
    }

    #[test]
    fn decodes_jpeg_clipboard_payload() {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&[127; 12], 2, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        let decoded = decode_clipboard_image(&jpeg, 1024).unwrap();
        assert_eq!((decoded.width, decoded.height, decoded.rgba.len()), (2, 2, 16));
    }

    #[test]
    fn png_roundtrip_and_decoded_size_limit() {
        let image = ClipboardImage {
            width: 8,
            height: 8,
            rgba: vec![127; 256],
        };
        let png = encode_png(&image, 1024, 1024).unwrap();
        assert_eq!(decode_clipboard_image(&png, 1024).unwrap(), image);
        assert!(decode_clipboard_image(&png, 128).is_err());
    }
}
