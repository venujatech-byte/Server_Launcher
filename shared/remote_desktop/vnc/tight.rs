#[derive(Default)]
struct TightDecoder {
    streams: [Option<flate2::Decompress>; 4],
}

impl TightDecoder {
    fn decode(
        &mut self,
        reader: &mut impl Read,
        width: usize,
        height: usize,
        compact_pixels: bool,
    ) -> io::Result<Vec<u8>> {
        let area = width
            .checked_mul(height)
            .filter(|area| *area <= 16 * 1024 * 1024)
            .ok_or_else(|| error("The VNC Tight rectangle exceeds the pixel limit."))?;
        let control = read_byte(reader)?;
        for (index, stream) in self.streams.iter_mut().enumerate() {
            if control & (1 << index) != 0 {
                *stream = None;
            }
        }
        let mode = control >> 4;
        if mode == 8 {
            let pixel = read_tight_pixel(reader, compact_pixels)?;
            let mut output = Vec::with_capacity(area * 4);
            for _ in 0..area {
                output.extend_from_slice(&pixel);
            }
            return Ok(output);
        }
        if mode == 9 || mode == 10 {
            let length = read_tight_length(reader)?;
            if length == 0 || length > MAX_TIGHT_COMPRESSED {
                return Err(error("The VNC Tight image exceeds the data limit."));
            }
            let mut encoded = vec![0; length];
            reader.read_exact(&mut encoded)?;
            let mut reader = image::ImageReader::new(io::Cursor::new(&encoded))
                .with_guessed_format()
                .map_err(|_| error("The VNC server sent an invalid Tight image."))?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(width as u32);
            limits.max_image_height = Some(height as u32);
            limits.max_alloc = Some((area * 4) as u64);
            reader.limits(limits);
            let image = reader
                .decode()
                .map_err(|_| error("The VNC server sent an invalid Tight image."))?;
            if image.width() as usize != width || image.height() as usize != height {
                return Err(error("The VNC Tight image has an unexpected size."));
            }
            return Ok(image.to_rgba8().into_raw());
        }
        if mode > 7 {
            return Err(error(
                "The VNC server sent an unsupported Tight subencoding.",
            ));
        }

        let stream_id = usize::from(mode & 3);
        let filter = if mode & 4 != 0 { read_byte(reader)? } else { 0 };
        let palette = if filter == 1 {
            let count = usize::from(read_byte(reader)?) + 1;
            let mut palette = Vec::with_capacity(count);
            for _ in 0..count {
                palette.push(read_tight_pixel(reader, compact_pixels)?);
            }
            Some(palette)
        } else {
            None
        };
        let pixel_bytes = if compact_pixels { 2 } else { 3 };
        let data_length = match filter {
            0 => area
                .checked_mul(pixel_bytes)
                .ok_or_else(|| error("The VNC Tight rectangle is too large."))?,
            1 => {
                let count = palette.as_ref().unwrap().len();
                if count <= 2 {
                    height
                        .checked_mul(width.div_ceil(8))
                        .ok_or_else(|| error("The VNC Tight palette is too large."))?
                } else {
                    area
                }
            }
            2 if !compact_pixels => area
                .checked_mul(3)
                .ok_or_else(|| error("The VNC Tight rectangle is too large."))?,
            2 => {
                return Err(error(
                    "The VNC Tight gradient filter requires 24-bit color.",
                ))
            }
            _ => return Err(error("The VNC server selected an unknown Tight filter.")),
        };
        let decoded = if data_length < 12 {
            let mut data = vec![0; data_length];
            reader.read_exact(&mut data)?;
            data
        } else {
            let length = read_tight_length(reader)?;
            if length == 0 || length > MAX_TIGHT_COMPRESSED {
                return Err(error("The VNC Tight data exceeds the compressed limit."));
            }
            let mut compressed = vec![0; length];
            reader.read_exact(&mut compressed)?;
            let stream =
                self.streams[stream_id].get_or_insert_with(|| flate2::Decompress::new(true));
            let mut decoded = Vec::with_capacity(data_length);
            let input_before = stream.total_in();
            stream
                .decompress_vec(&compressed, &mut decoded, flate2::FlushDecompress::Sync)
                .map_err(|_| error("The VNC server sent invalid Tight compressed data."))?;
            if stream.total_in() - input_before != compressed.len() as u64
                || decoded.len() != data_length
            {
                return Err(error("The VNC Tight data is truncated or oversized."));
            }
            decoded
        };
        match filter {
            0 => decode_tight_pixels(&decoded, compact_pixels),
            1 => decode_tight_palette(&decoded, width, height, palette.unwrap()),
            2 => Ok(decode_tight_gradient(&decoded, width, height)),
            _ => unreachable!(),
        }
    }
}

fn read_byte(reader: &mut impl Read) -> io::Result<u8> {
    let mut byte = [0];
    reader.read_exact(&mut byte)?;
    Ok(byte[0])
}

fn read_tight_length(reader: &mut impl Read) -> io::Result<usize> {
    let first = read_byte(reader)?;
    let mut length = usize::from(first & 0x7f);
    if first & 0x80 != 0 {
        let second = read_byte(reader)?;
        length |= usize::from(second & 0x7f) << 7;
        if second & 0x80 != 0 {
            length |= usize::from(read_byte(reader)?) << 14;
        }
    }
    Ok(length)
}

fn read_tight_pixel(reader: &mut impl Read, compact_pixels: bool) -> io::Result<[u8; 4]> {
    let length = if compact_pixels { 2 } else { 3 };
    let mut bytes = [0; 3];
    reader.read_exact(&mut bytes[..length])?;
    let mut data = &bytes[..length];
    take_pixel(&mut data, compact_pixels)
}

fn decode_tight_pixels(data: &[u8], compact_pixels: bool) -> io::Result<Vec<u8>> {
    let mut data = data;
    let mut output = Vec::with_capacity(data.len() / if compact_pixels { 2 } else { 3 } * 4);
    while !data.is_empty() {
        output.extend_from_slice(&take_pixel(&mut data, compact_pixels)?);
    }
    Ok(output)
}

fn decode_tight_palette(
    data: &[u8],
    width: usize,
    height: usize,
    palette: Vec<[u8; 4]>,
) -> io::Result<Vec<u8>> {
    let area = width * height;
    let mut output = Vec::with_capacity(area * 4);
    let mut data = data;
    if palette.len() <= 2 {
        for _ in 0..height {
            let row = take_bytes(&mut data, width.div_ceil(8))?;
            for x in 0..width {
                let index = usize::from((row[x / 8] >> (7 - x % 8)) & 1);
                output.extend_from_slice(
                    palette.get(index).ok_or_else(|| {
                        error("The VNC Tight palette references a missing color.")
                    })?,
                );
            }
        }
    } else {
        for index in take_bytes(&mut data, area)? {
            output.extend_from_slice(
                palette
                    .get(usize::from(*index))
                    .ok_or_else(|| error("The VNC Tight palette references a missing color."))?,
            );
        }
    }
    if !data.is_empty() {
        return Err(error("The VNC Tight palette contains trailing data."));
    }
    Ok(output)
}

fn decode_tight_gradient(data: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut output = vec![0; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) * 4;
            for channel in 0..3 {
                let left = if x > 0 {
                    output[index - 4 + channel]
                } else {
                    0
                };
                let up = if y > 0 {
                    output[index - width * 4 + channel]
                } else {
                    0
                };
                let upper_left = if x > 0 && y > 0 {
                    output[index - width * 4 - 4 + channel]
                } else {
                    0
                };
                let estimate = i16::from(left) + i16::from(up) - i16::from(upper_left);
                let estimate = estimate
                    .clamp(i16::from(left.min(up)), i16::from(left.max(up)))
                    .clamp(0, 255) as u8;
                output[index + channel] =
                    estimate.wrapping_add(data[(y * width + x) * 3 + channel]);
            }
            output[index + 3] = 255;
        }
    }
    output
}
