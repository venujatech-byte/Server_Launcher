fn read_rectangle(
    stream: &mut impl Read,
    size: [usize; 2],
    state: &Mutex<Connection>,
    pixels: &mut Vec<u8>,
    last: bool,
    compact_pixels: bool,
    zrle: &mut ZrleDecoder,
    tight: &mut TightDecoder,
) -> io::Result<Option<[usize; 2]>> {
    let mut rect = [0; 12];
    stream.read_exact(&mut rect)?;
    let field = |i| usize::from(u16::from_be_bytes([rect[i], rect[i + 1]]));
    let [x, y, w, h] = [field(0), field(2), field(4), field(6)];
    let encoding = i32::from_be_bytes([rect[8], rect[9], rect[10], rect[11]]);
    if encoding == RICH_CURSOR {
        let cursor = if w == 0 || h == 0 {
            None
        } else {
            if w > 256 || h > 256 || x >= w || y >= h {
                return Err(error("The VNC server sent an invalid cursor shape."));
            }
            Some(Arc::new(read_cursor(stream, w, h, compact_pixels)?))
        };
        let mut state = state.lock().unwrap();
        state.vnc_cursor = cursor;
        if w != 0 && h != 0 {
            state.vnc_cursor_hotspot = [x, y];
        }
        state.vnc_cursor_revision = state.vnc_cursor_revision.wrapping_add(1);
        return Ok(None);
    }
    if encoding == X_CURSOR {
        let cursor = if w == 0 || h == 0 {
            None
        } else {
            if w > 256 || h > 256 || x >= w || y >= h {
                return Err(error("The VNC server sent an invalid cursor shape."));
            }
            Some(Arc::new(read_x_cursor(stream, w, h)?))
        };
        let mut state = state.lock().unwrap();
        state.vnc_cursor = cursor;
        if w != 0 && h != 0 {
            state.vnc_cursor_hotspot = [x, y];
        }
        state.vnc_cursor_revision = state.vnc_cursor_revision.wrapping_add(1);
        return Ok(None);
    }
    if POINTER_POS.contains(&encoding) {
        let mut state = state.lock().unwrap();
        state.vnc_cursor_position = (x <= size[0] && y <= size[1]).then_some([x, y]);
        return Ok(None);
    }
    if encoding == EXTENDED_DESKTOP_SIZE {
        let mut header = [0; 4];
        stream.read_exact(&mut header)?;
        let mut screen = [0; 16];
        for _ in 0..header[0] {
            stream.read_exact(&mut screen)?;
        }
        let mut state = state.lock().unwrap();
        if x == 1 && y != 0 {
            state.status = format!("VNC server rejected the resolution change (code {y})");
            return Ok(None);
        }
        state.vnc_screen = (header[0] == 1).then_some(screen);
        if x == 1 {
            state.status = format!("VNC resolution changed to {w} × {h}");
        }
        if [w, h] == size {
            return Ok(None);
        }
        state.framebuffer.resize([w, h]).map_err(error)?;
        return Ok(Some([w, h]));
    }
    if encoding == DESKTOP_SIZE {
        if !last {
            return Err(error("The VNC server sent an invalid desktop size update."));
        }
        state
            .lock()
            .unwrap()
            .framebuffer
            .resize([w, h])
            .map_err(error)?;
        return Ok(Some([w, h]));
    }
    if w == 0 || h == 0 || x + w > size[0] || y + h > size[1] {
        return Err(error("The VNC server sent an invalid rectangle."));
    }
    let region = Region {
        origin: [x, y],
        size: [w, h],
    };
    match encoding {
        RAW => {
            // Decode in row groups to bound the temporary pixel buffer.
            for row in (0..h).step_by(64) {
                let rows = (h - row).min(64);
                pixels.resize(w * rows * 4, 0);
                if compact_pixels {
                    stream.read_exact(&mut pixels[..w * rows * 2])?;
                    expand_rgb565(pixels);
                } else {
                    stream.read_exact(pixels)?;
                }
                state
                    .lock()
                    .unwrap()
                    .framebuffer
                    .write_rgba(
                        Region {
                            origin: [x, y + row],
                            size: [w, rows],
                        },
                        pixels,
                    )
                    .map_err(error)?;
            }
        }
        COPY_RECT => {
            let mut origin = [0; 4];
            stream.read_exact(&mut origin)?;
            let source = [
                usize::from(u16::from_be_bytes([origin[0], origin[1]])),
                usize::from(u16::from_be_bytes([origin[2], origin[3]])),
            ];
            state
                .lock()
                .unwrap()
                .framebuffer
                .copy_rect(source, region)
                .map_err(error)?;
        }
        ZRLE => {
            let mut length = [0; 4];
            stream.read_exact(&mut length)?;
            let length = u32::from_be_bytes(length) as usize;
            if length > MAX_ZRLE_COMPRESSED {
                return Err(error(
                    "The VNC ZRLE rectangle exceeds the compressed data limit.",
                ));
            }
            let mut compressed = vec![0; length];
            stream.read_exact(&mut compressed)?;
            let decoded = zrle.decompress(&compressed, w, h, compact_pixels)?;
            let mut state = state.lock().unwrap();
            state
                .framebuffer
                .write_rgba(region, &decoded)
                .map_err(error)?;
        }
        TIGHT => {
            let decoded = tight.decode(stream, w, h, compact_pixels)?;
            state
                .lock()
                .unwrap()
                .framebuffer
                .write_rgba(region, &decoded)
                .map_err(error)?;
        }
        _ => {
            return Err(error(
                "The VNC server sent an unsupported framebuffer encoding.",
            ))
        }
    }
    Ok(None)
}

fn read_cursor(
    stream: &mut impl Read,
    width: usize,
    height: usize,
    compact_pixels: bool,
) -> io::Result<egui::ColorImage> {
    let area = width
        .checked_mul(height)
        .filter(|area| *area <= 256 * 256)
        .ok_or_else(|| error("The VNC cursor exceeds the image limit."))?;
    let pixel_bytes = if compact_pixels { 2 } else { 4 };
    let mut pixels = vec![0; area * pixel_bytes];
    stream.read_exact(&mut pixels)?;
    if compact_pixels {
        pixels.resize(area * 4, 0);
        expand_rgb565(&mut pixels);
    }
    let mask_stride = width.div_ceil(8);
    let mut mask = vec![0; mask_stride * height];
    stream.read_exact(&mut mask)?;
    let colors = pixels
        .chunks_exact(4)
        .zip((0..area).map(|i| {
            mask[i / width * mask_stride + (i % width) / 8] & (0x80 >> (i % width % 8)) != 0
        }))
        .map(|(pixel, visible)| {
            egui::Color32::from_rgba_unmultiplied(
                pixel[0],
                pixel[1],
                pixel[2],
                if visible { 255 } else { 0 },
            )
        })
        .collect();
    Ok(egui::ColorImage {
        size: [width, height],
        pixels: colors,
    })
}

fn read_x_cursor(
    stream: &mut impl Read,
    width: usize,
    height: usize,
) -> io::Result<egui::ColorImage> {
    let mut rgb = [0; 6];
    stream.read_exact(&mut rgb)?;
    let stride = width.div_ceil(8);
    let bytes = stride * height;
    let mut bitmap = vec![0; bytes];
    let mut mask = vec![0; bytes];
    stream.read_exact(&mut bitmap)?;
    stream.read_exact(&mut mask)?;
    let pixels = (0..width * height)
        .map(|i| {
            let bit = 0x80 >> (i % width % 8);
            let row_byte = i / width * stride + (i % width) / 8;
            let color = if bitmap[row_byte] & bit != 0 {
                &rgb[..3]
            } else {
                &rgb[3..]
            };
            egui::Color32::from_rgba_unmultiplied(
                color[0],
                color[1],
                color[2],
                if mask[row_byte] & bit != 0 { 255 } else { 0 },
            )
        })
        .collect();
    Ok(egui::ColorImage {
        size: [width, height],
        pixels,
    })
}
