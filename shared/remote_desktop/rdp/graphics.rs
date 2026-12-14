fn publish_damage(
    regions: &mut Vec<Region>,
    image: &DecodedImage,
    width: u16,
    height: u16,
    state: &Arc<Mutex<Connection>>,
    ctx: &egui::Context,
    converted_pixels: &mut Vec<egui::Color32>,
    merged_regions: &mut Vec<Region>,
) -> io::Result<()> {
    if regions.is_empty() {
        return Ok(());
    }
    let prepared = prepare_damage(
        regions,
        image.data(),
        image.stride(),
        width,
        height,
        converted_pixels,
        merged_regions,
    )?;
    let mut shared = state.lock().unwrap();
    for (region, range) in prepared {
        shared
            .framebuffer
            .write_colors(region, &converted_pixels[range])
            .map_err(error)?;
    }
    regions.clear();
    drop(shared);
    ctx.request_repaint();
    Ok(())
}

fn prepare_damage(
    regions: &[Region],
    data: &[u8],
    stride: usize,
    width: u16,
    height: u16,
    pixels: &mut Vec<egui::Color32>,
    merged_regions: &mut Vec<Region>,
) -> io::Result<Vec<(Region, Range<usize>)>> {
    pixels.clear();
    merged_regions.clear();
    let minimum_stride = usize::from(width)
        .checked_mul(4)
        .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
    if stride < minimum_stride {
        return Err(error("The RDP server reported invalid framebuffer damage."));
    }
    let frame_pixels = usize::from(width)
        .checked_mul(usize::from(height))
        .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
    let mut use_full_frame = false;
    for &region in regions {
        let [x, y] = region.origin;
        let [w, h] = region.size;
        let right = x
            .checked_add(w)
            .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
        let bottom = y
            .checked_add(h)
            .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
        if w == 0 || h == 0 || right > usize::from(width) || bottom > usize::from(height) {
            return Err(error("The RDP server reported invalid framebuffer damage."));
        }
        if use_full_frame {
            continue;
        }
        let mut merged = region;
        let mut index = 0;
        while index < merged_regions.len() {
            let other = merged_regions[index];
            if merged.intersects(other) {
                merged = merged.union(other);
                merged_regions.swap_remove(index);
                index = 0;
            } else {
                index += 1;
            }
        }
        if merged_regions.len() == MAX_RDP_DAMAGE_REGIONS {
            merged_regions.clear();
            use_full_frame = true;
            continue;
        }
        merged_regions.push(merged);
    }
    let damaged_pixels = merged_regions
        .iter()
        .try_fold(0usize, |total, region| {
            total.checked_add(region.size[0].checked_mul(region.size[1])?)
        })
        .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
    let full_frame = [Region {
        origin: [0, 0],
        size: [usize::from(width), usize::from(height)],
    }];
    let regions = if use_full_frame || damaged_pixels >= frame_pixels {
        &full_frame[..]
    } else {
        merged_regions.as_slice()
    };
    let mut prepared = Vec::with_capacity(regions.len());
    for &region in regions {
        let [x, y] = region.origin;
        let [w, h] = region.size;
        let bottom = y + h;
        let count = w
            .checked_mul(h)
            .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
        pixels
            .try_reserve(count)
            .map_err(|_| error("Could not allocate the RDP frame update."))?;
        let start = pixels.len();
        for row in y..bottom {
            let byte_start = row
                .checked_mul(stride)
                .and_then(|offset| x.checked_mul(4).and_then(|x| offset.checked_add(x)))
                .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
            let byte_end =
                byte_start
                    .checked_add(w.checked_mul(4).ok_or_else(|| {
                        error("The RDP server reported invalid framebuffer damage.")
                    })?)
                    .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
            let row_data = data
                .get(byte_start..byte_end)
                .ok_or_else(|| error("The RDP server reported invalid framebuffer damage."))?;
            pixels.extend(
                row_data
                    .chunks_exact(4)
                    .map(|pixel| egui::Color32::from_rgb(pixel[0], pixel[1], pixel[2])),
            );
        }
        prepared.push((region, start..pixels.len()));
    }
    Ok(prepared)
}

struct EgfxHandler {
    color_profile: RdpColorProfile,
    avc_enabled: bool,
}

impl GraphicsPipelineHandler for EgfxHandler {
    #[cfg(debug_assertions)]
    fn on_capabilities_confirmed(&mut self, caps: &ironrdp_egfx::pdu::CapabilitySet) {
        if super::stats::enabled() {
            let _ = writeln!(io::stderr(), "[SL_RD] EGFX confirmed {caps:?} decoder={}", self.avc_enabled);
        }
    }

    fn capabilities(&self) -> Vec<ironrdp_egfx::pdu::CapabilitySet> {
        use ironrdp_egfx::pdu::{CapabilitiesV107Flags, CapabilitiesV8Flags, CapabilitySet as Cap};
        if !self.avc_enabled {
            match self.color_profile {
                RdpColorProfile::GfxRfx => {
                    return vec![Cap::V8 {
                        flags: CapabilitiesV8Flags::SMALL_CACHE,
                    }];
                }
                RdpColorProfile::GfxRfxProgressive => {
                    return vec![Cap::V10_7 {
                        flags: CapabilitiesV107Flags::AVC_DISABLED
                            | CapabilitiesV107Flags::SMALL_CACHE,
                    }];
                }
                _ => {}
            }
            use ironrdp_egfx::pdu::{
                CapabilitiesV10Flags, CapabilitiesV103Flags, CapabilitiesV104Flags,
                CapabilitiesV81Flags,
            };
            let no_avc = CapabilitiesV104Flags::AVC_DISABLED | CapabilitiesV104Flags::SMALL_CACHE;
            return vec![
                Cap::V10_7 {
                    flags: CapabilitiesV107Flags::AVC_DISABLED | CapabilitiesV107Flags::SMALL_CACHE,
                },
                Cap::V10_6 { flags: no_avc },
                Cap::V10_5 { flags: no_avc },
                Cap::V10_4 { flags: no_avc },
                Cap::V10_3 {
                    flags: CapabilitiesV103Flags::AVC_DISABLED,
                },
                Cap::V10_2 {
                    flags: CapabilitiesV10Flags::AVC_DISABLED
                        | CapabilitiesV10Flags::SMALL_CACHE,
                },
                Cap::V10 {
                    flags: CapabilitiesV10Flags::AVC_DISABLED
                        | CapabilitiesV10Flags::SMALL_CACHE,
                },
                Cap::V8_1 {
                    flags: CapabilitiesV81Flags::SMALL_CACHE,
                },
                Cap::V8 {
                    flags: CapabilitiesV8Flags::SMALL_CACHE,
                },
            ];
        }
        match self.color_profile {
            RdpColorProfile::GfxRfx => vec![Cap::V8 {
                flags: CapabilitiesV8Flags::SMALL_CACHE,
            }],
            RdpColorProfile::GfxAvc420 => vec![
                Cap::V8_1 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV81Flags::AVC420_ENABLED
                        | ironrdp_egfx::pdu::CapabilitiesV81Flags::SMALL_CACHE,
                },
                Cap::V8 {
                    flags: CapabilitiesV8Flags::SMALL_CACHE,
                },
            ],
            RdpColorProfile::GfxAvc444 => vec![
                Cap::V10_7 {
                    flags: CapabilitiesV107Flags::SMALL_CACHE,
                },
                Cap::V8_1 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV81Flags::AVC420_ENABLED
                        | ironrdp_egfx::pdu::CapabilitiesV81Flags::SMALL_CACHE,
                },
                Cap::V8 {
                    flags: CapabilitiesV8Flags::SMALL_CACHE,
                },
            ],
            RdpColorProfile::GfxRfxProgressive => vec![Cap::V10_7 {
                flags: CapabilitiesV107Flags::AVC_DISABLED | CapabilitiesV107Flags::SMALL_CACHE,
            }],
            _ => vec![
                Cap::V10_7 {
                    flags: CapabilitiesV107Flags::SMALL_CACHE,
                },
                Cap::V10_6 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV104Flags::SMALL_CACHE,
                },
                Cap::V10_5 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV104Flags::SMALL_CACHE,
                },
                Cap::V10_4 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV104Flags::SMALL_CACHE,
                },
                Cap::V10_3 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV103Flags::empty(),
                },
                Cap::V10_2 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV10Flags::SMALL_CACHE,
                },
                Cap::V10_1,
                Cap::V10 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV10Flags::SMALL_CACHE,
                },
                Cap::V8_1 {
                    flags: ironrdp_egfx::pdu::CapabilitiesV81Flags::AVC420_ENABLED
                        | ironrdp_egfx::pdu::CapabilitiesV81Flags::SMALL_CACHE,
                },
                Cap::V8 {
                    flags: CapabilitiesV8Flags::SMALL_CACHE,
                },
            ],
        }
    }
}
