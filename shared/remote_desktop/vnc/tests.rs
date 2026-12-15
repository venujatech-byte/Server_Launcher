#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn continuous_updates_and_fence_reply_wire_format() {
        let mut request = Vec::new();
        enable_continuous_updates(&mut request, [1920, 1080]).unwrap();
        assert_eq!(request, [150, 1, 0, 0, 0, 0, 7, 128, 4, 56]);

        let (reply, length) = fence_response([0, 0, 0, 128, 0, 0, 5, 1], &[42]).unwrap();
        assert_eq!(&reply[..length], &[248, 0, 0, 0, 0, 0, 0, 1, 1, 42]);
        assert!(fence_response([0; 8], &[]).is_none());
    }

    #[test]
    fn expands_packed_vnc_pixels_in_place() {
        let mut pixels = [0x00, 0xf8, 0xe0, 0x07, 0x1f, 0x00, 0, 0, 0, 0, 0, 0];
        expand_rgb565(&mut pixels);
        assert_eq!(pixels, [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn decodes_rich_cursor_mask_and_rgb_pixels() {
        let mut wire = &[255, 0, 0, 0, 0, 255, 0, 0, 0b1000_0000][..];
        let image = read_cursor(&mut wire, 2, 1, false).unwrap();
        assert_eq!(image.pixels[0], egui::Color32::RED);
        assert_eq!(image.pixels[1].a(), 0);
    }

    #[test]
    fn rejects_invalid_classic_password_lengths_before_reading_the_server() {
        let mut stream = io::Cursor::new(Vec::<u8>::new());
        assert!(
            handshake(&mut stream, true, None, Some(b"123456789"), false)
                .unwrap_err()
                .to_string()
                .contains("8 bytes")
        );
        assert!(handshake(&mut stream, true, None, Some(b""), false)
            .unwrap_err()
            .to_string()
            .contains("empty"));
    }

    #[test]
    fn decodes_x_cursor_colors_and_transparency_mask() {
        let mut wire = &[255, 0, 0, 0, 0, 255, 0b1000_0000, 0b1000_0000][..];
        let image = read_x_cursor(&mut wire, 2, 1).unwrap();
        assert_eq!(image.pixels[0], egui::Color32::RED);
        assert_eq!(image.pixels[1].a(), 0);
    }

    #[test]
    fn automatic_vnc_quality_honors_manual_pixel_depth() {
        assert!(use_rgb565(Quality::Auto, 16));
        assert!(!use_rgb565(Quality::Auto, 24));
        assert!(!use_rgb565(Quality::Auto, 32));
        assert!(use_rgb565(Quality::Fast, 32));
        assert!(!use_rgb565(Quality::Good, 16));
        assert!(!use_rgb565(Quality::Best, 16));
    }

    #[test]
    fn tight_quality_maps_presets_to_server_hints_only_when_enabled() {
        assert!(tight_quality_encodings(Quality::Auto, true).is_empty());
        assert!(tight_quality_encodings(Quality::Best, false).is_empty());
        assert_eq!(
            tight_quality_encodings(Quality::Fast, true),
            vec![COMPRESS_LEVEL_0 + 1, QUALITY_LEVEL_0 + 3]
        );
        assert_eq!(
            tight_quality_encodings(Quality::Good, true),
            vec![COMPRESS_LEVEL_0 + 5, QUALITY_LEVEL_0 + 6]
        );
        assert_eq!(
            tight_quality_encodings(Quality::Best, true),
            vec![COMPRESS_LEVEL_0 + 9, QUALITY_LEVEL_0 + 9]
        );
    }

    #[test]
    fn decodes_zrle_raw_solid_palette_and_rle_tiles() {
        let raw = decode_zrle_tiles(&[0, 255, 0, 0, 0, 255, 0], 2, 1, false).unwrap();
        assert_eq!(&raw, &[255, 0, 0, 255, 0, 255, 0, 255]);

        let solid = decode_zrle_tiles(&[1, 0, 0, 255], 2, 1, false).unwrap();
        assert_eq!(&solid, &[0, 0, 255, 255, 0, 0, 255, 255]);

        let packed =
            decode_zrle_tiles(&[2, 255, 0, 0, 0, 255, 0, 0b0100_0000], 2, 1, false).unwrap();
        assert_eq!(&packed, &[255, 0, 0, 255, 0, 255, 0, 255]);

        let rle = decode_zrle_tiles(&[128, 255, 0, 0, 1], 2, 1, false).unwrap();
        assert_eq!(&rle, &[255, 0, 0, 255, 255, 0, 0, 255]);

        let palette_rle = decode_zrle_tiles(&[129, 0, 0, 255, 0x80, 1], 2, 1, false).unwrap();
        assert_eq!(&palette_rle, &[0, 0, 255, 255, 0, 0, 255, 255]);

        let rgb565 = decode_zrle_tiles(&[0, 0x00, 0xf8], 1, 1, true).unwrap();
        assert_eq!(&rgb565, &[255, 0, 0, 255]);
    }

    #[test]
    fn rejects_zrle_tile_overruns_and_truncated_pixels() {
        assert!(decode_zrle_tiles(&[128, 0, 0, 0, 255, 255], 1, 1, false).is_err());
        assert!(decode_zrle_tiles(&[0, 0], 1, 1, false).is_err());
    }

    #[test]
    fn decodes_tight_fill_copy_palette_and_gradient() {
        let mut decoder = TightDecoder::default();
        let fill = decoder
            .decode(&mut &[0x80, 10, 20, 30][..], 2, 1, false)
            .unwrap();
        assert_eq!(fill, [10, 20, 30, 255, 10, 20, 30, 255]);

        let copy = decoder
            .decode(&mut &[0x00, 10, 20, 30][..], 1, 1, false)
            .unwrap();
        assert_eq!(copy, [10, 20, 30, 255]);

        let palette = decoder
            .decode(
                &mut &[0x40, 1, 1, 255, 0, 0, 0, 255, 0, 0b0100_0000][..],
                2,
                1,
                false,
            )
            .unwrap();
        assert_eq!(palette, [255, 0, 0, 255, 0, 255, 0, 255]);

        let gradient = decoder
            .decode(&mut &[0x40, 2, 10, 20, 30, 1, 2, 3][..], 2, 1, false)
            .unwrap();
        assert_eq!(gradient, [10, 20, 30, 255, 11, 22, 33, 255]);
    }

    #[test]
    fn decodes_tight_compressed_blocks_and_resets_streams() {
        use flate2::{write::ZlibEncoder, Compression};

        let first = [10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
        let second = [120, 110, 100, 90, 80, 70, 60, 50, 40, 30, 20, 10];
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&first).unwrap();
        encoder.flush().unwrap();
        let first_block = std::mem::take(encoder.get_mut());
        encoder.write_all(&second).unwrap();
        encoder.flush().unwrap();
        let second_block = std::mem::take(encoder.get_mut());

        let mut decoder = TightDecoder::default();
        let mut first_wire = vec![0x01]; // Reset Tight stream zero, then use copy filter.
        first_wire.extend_from_slice(&encode_tight_length(first_block.len()));
        first_wire.extend_from_slice(&first_block);
        let decoded = decoder
            .decode(&mut first_wire.as_slice(), 4, 1, false)
            .unwrap();
        assert_eq!(
            decoded,
            [10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255,]
        );

        let mut second_wire = vec![0x00]; // Reuse the persistent zlib stream.
        second_wire.extend_from_slice(&encode_tight_length(second_block.len()));
        second_wire.extend_from_slice(&second_block);
        assert_eq!(
            decoder
                .decode(&mut second_wire.as_slice(), 4, 1, false)
                .unwrap(),
            [120, 110, 100, 255, 90, 80, 70, 255, 60, 50, 40, 255, 30, 20, 10, 255]
        );
    }

    #[test]
    fn decodes_tight_jpeg_and_rejects_bad_dimensions() {
        let mut encoded = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut encoded)
            .encode(&[255, 0, 0], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        let mut wire = vec![0x90];
        wire.extend_from_slice(&encode_tight_length(encoded.len()));
        wire.extend_from_slice(&encoded);

        let mut decoder = TightDecoder::default();
        let decoded = decoder.decode(&mut wire.as_slice(), 1, 1, false).unwrap();
        assert_eq!(decoded.len(), 4);
        assert_eq!(decoded[3], 255);

        assert!(decoder.decode(&mut wire.as_slice(), 2, 1, false).is_err());
    }

    #[test]
    fn decodes_tight_png() {
        use image::ImageEncoder;

        let mut encoded = Vec::new();
        image::codecs::png::PngEncoder::new(&mut encoded)
            .write_image(&[12, 34, 56, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let mut wire = vec![0xa0];
        wire.extend_from_slice(&encode_tight_length(encoded.len()));
        wire.extend_from_slice(&encoded);

        assert_eq!(
            TightDecoder::default()
                .decode(&mut wire.as_slice(), 1, 1, false)
                .unwrap(),
            [12, 34, 56, 255]
        );
    }

    fn encode_tight_length(length: usize) -> Vec<u8> {
        let mut length = length;
        let mut result = Vec::new();
        loop {
            let mut byte = (length & 0x7f) as u8;
            length >>= 7;
            if length != 0 {
                byte |= 0x80;
            }
            result.push(byte);
            if length == 0 {
                return result;
            }
        }
    }

    #[test]
    fn writes_classic_clipboard_message() {
        let mut wire = Vec::new();
        assert!(Input::ClipboardText("aé".into()).write(&mut wire).unwrap());
        assert_eq!(wire, [6, 0, 0, 0, 0, 0, 0, 2, b'a', 0xe9]);
    }

    #[test]
    fn writes_unicode_text_as_x11_keysyms() {
        let mut wire = Vec::new();
        assert!(!Input::UnicodeText('é').write(&mut wire).unwrap());
        assert_eq!(wire, [4, 1, 0, 0, 0, 0, 0, 0xe9, 4, 0, 0, 0, 0, 0, 0, 0xe9]);
        let mut unicode_wire = Vec::new();
        assert!(!Input::UnicodeText('界').write(&mut unicode_wire).unwrap());
        assert_eq!(
            unicode_wire,
            [4, 1, 0, 0, 0x01, 0x00, 0x75, 0x4c, 4, 0, 0, 0, 0x01, 0x00, 0x75, 0x4c,]
        );
        assert!(clipboard_unsupported_reason(&Input::ClipboardText("界".into())).is_some());
    }

    #[test]
    fn identifies_classic_clipboard_format_limits() {
        assert_eq!(
            clipboard_unsupported_reason(&Input::ClipboardText("hello é".into())),
            None
        );
        assert!(clipboard_unsupported_reason(&Input::ClipboardText("hello ✓".into())).is_some());
        let gate = super::super::clipboard_image::ImageSendGate::default();
        gate.set_enabled(true);
        assert!(clipboard_unsupported_reason(&Input::ClipboardImage(
            super::super::clipboard_image::ClipboardImage {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            },
            gate.enabled_epoch().unwrap(),
        ))
        .is_some());
    }

    #[test]
    fn writes_pointer_motion_with_current_button_mask() {
        let mut wire = Vec::new();
        assert!(!Input::PointerMove {
            x: 0x1234,
            y: 0x5678,
            buttons: 1,
        }
        .write(&mut wire)
        .unwrap());
        assert_eq!(wire, [5, 1, 0x12, 0x34, 0x56, 0x78]);
    }

    #[test]
    fn full_input_queue_drops_only_pointer_motion() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let overflow = AtomicBool::new(false);
        sender
            .try_send(Input::Key {
                keysym: 0xff0d,
                physical_key: None,
                pressed: true,
            })
            .unwrap();
        enqueue_input(
            &sender,
            &overflow,
            Input::PointerMove {
                x: 10,
                y: 20,
                buttons: 0,
            },
        );
        assert!(!overflow.load(Ordering::Acquire));
        enqueue_input(
            &sender,
            &overflow,
            Input::Pointer {
                x: 10,
                y: 20,
                buttons: 1,
            },
        );
        assert!(overflow.load(Ordering::Acquire));
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn ignores_extra_pointer_buttons_in_classic_rfb() {
        let mut wire = Vec::new();
        assert!(!Input::PointerExtra {
            x: 1,
            y: 2,
            button: 1,
            pressed: true,
        }
        .write(&mut wire)
        .unwrap());
        assert!(wire.is_empty());
    }

    #[test]
    fn reconnect_backoff_grows_and_adds_bounded_jitter() {
        assert_eq!(reconnect_delay(0, 0), Duration::from_secs(1));
        assert_eq!(reconnect_delay(4, 4_000), Duration::from_secs(20));
    }

    #[test]
    fn allows_up_to_five_retries_for_initial_failures() {
        assert!(should_retry(true, 0));
        assert!(should_retry(true, 4));
        assert!(!should_retry(true, 5));
        assert!(!should_retry(false, 0));
    }

    #[test]
    fn authentication_failures_do_not_retry_automatically() {
        assert!(!should_retry_after(
            true,
            0,
            Some(io::ErrorKind::PermissionDenied)
        ));
        assert!(should_retry_after(true, 0, Some(io::ErrorKind::TimedOut)));
    }

    #[test]
    fn counts_only_received_bytes() {
        let received_bytes = Arc::new(AtomicU64::new(0));
        let mut reader = CountReads {
            stream: &b"frame"[..],
            received_bytes: received_bytes.clone(),
        };
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"frame");
        assert_eq!(received_bytes.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn discard_leaves_following_message_unread() {
        let mut stream = &b"skipnext"[..];
        discard_clipboard(&mut stream, 4).unwrap();
        assert_eq!(stream, b"next");
        assert!(discard_clipboard(&mut stream, 5).is_err());
    }

    struct Transcript {
        incoming: io::Cursor<Vec<u8>>,
        outgoing: Vec<u8>,
    }

    impl Read for Transcript {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.incoming.read(buffer)
        }
    }

    impl Write for Transcript {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.outgoing.write(buffer)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn resize_message_preserves_screen_identity_and_flags() {
        let mut screen = [0; 16];
        screen[3] = 7;
        screen[15] = 9;
        let mut wire = Vec::new();
        Input::VncResize {
            size: [1280, 720],
            screen,
        }
        .write(&mut wire)
        .unwrap();
        assert_eq!(
            wire,
            [251, 0, 5, 0, 2, 208, 1, 0, 0, 0, 0, 7, 0, 0, 0, 0, 5, 0, 2, 208, 0, 0, 0, 9]
        );
    }

    #[test]
    fn direct_vnc_connects_to_a_reachable_local_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || listener.accept().unwrap());
        let host: SshRemoteHost =
            serde_json::from_str(r#"{"id":"test","name":"Test","host":"127.0.0.1"}"#).unwrap();
        let stream = open_direct(&host, port, 1).unwrap();
        assert_eq!(stream.peer_addr().unwrap().port(), port);
        server.join().unwrap();
    }

    #[test]
    fn classic_auth_uses_only_the_first_eight_password_bytes() {
        let challenge = [0x42; 16];
        assert_eq!(
            *response(b"abcdefgh-extra", challenge),
            *response(b"abcdefgh", challenge)
        );
    }

    #[test]
    fn configured_password_never_accepts_none_security() {
        let mut peer = Transcript {
            incoming: io::Cursor::new(b"RFB 003.008\n\x01\x01".to_vec()),
            outgoing: Vec::new(),
        };
        assert!(handshake(&mut peer, true, None, Some(b"test"), false).is_err());
        assert_eq!(peer.outgoing, b"RFB 003.008\n");
    }

    #[test]
    fn only_password_security_offers_request_a_password() {
        let mut password_offer = Transcript {
            incoming: io::Cursor::new(b"RFB 003.008\n\x01\x02".to_vec()),
            outgoing: Vec::new(),
        };
        assert_eq!(
            handshake(&mut password_offer, true, None, None, false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );

        let mut unsupported_offer = Transcript {
            incoming: io::Cursor::new(b"RFB 003.008\n\x01\x13".to_vec()),
            outgoing: Vec::new(),
        };
        assert_eq!(
            handshake(&mut unsupported_offer, true, None, None, false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Other
        );
    }

    #[test]
    fn password_handshake_sends_response_then_client_init() {
        let mut input = b"RFB 003.008\n\x02\x01\x02".to_vec();
        input.extend_from_slice(&[0; 16]);
        input.extend_from_slice(&[0; 4]);
        input.extend_from_slice(&[0, 16, 0, 8]);
        input.extend_from_slice(&[0; 20]);
        let mut peer = Transcript {
            incoming: io::Cursor::new(input),
            outgoing: Vec::new(),
        };
        assert_eq!(
            handshake(&mut peer, true, None, Some(b"test"), false).unwrap(),
            [16, 8]
        );
        assert_eq!(&peer.outgoing[..13], b"RFB 003.008\n\x02");
        assert_eq!(&peer.outgoing[13..29], &*response(b"test", [0; 16]));
        assert_eq!(&peer.outgoing[29..], &[1]);
    }

    #[test]
    fn vencrypt_plain_username_auth_is_only_allowed_inside_the_ssh_tunnel() {
        let mut direct = Transcript {
            incoming: io::Cursor::new(Vec::new()),
            outgoing: Vec::new(),
        };
        assert_eq!(
            handshake(&mut direct, true, Some(b"alice"), Some(b"secret"), false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(direct.outgoing.is_empty());

        let mut input = b"RFB 003.008\n\x01\x13".to_vec();
        input.extend_from_slice(&[0, 2]); // VeNCrypt 0.2
        input.extend_from_slice(&[0, 2]); // Success, two subtypes follow
        input.extend_from_slice(&[0x00, 0x00, 0x01, 0x03]); // VeNCrypt TLSPlain
        input.extend_from_slice(&[0x00, 0x00, 0x01, 0x00]); // VeNCrypt Plain
        input.extend_from_slice(&[0; 4]); // SecurityResult
        input.extend_from_slice(&[0, 16, 0, 8]);
        input.extend_from_slice(&[0; 20]);
        let mut peer = Transcript {
            incoming: io::Cursor::new(input),
            outgoing: Vec::new(),
        };

        assert_eq!(
            handshake(
                &mut peer,
                true,
                Some(b"alice"),
                Some(b"correct horse"),
                true,
            )
            .unwrap(),
            [16, 8]
        );
        let mut expected = b"RFB 003.008\n".to_vec();
        expected.extend_from_slice(&[19, 0, 2]);
        expected.extend_from_slice(&256u32.to_be_bytes());
        expected.extend_from_slice(&5u32.to_be_bytes());
        expected.extend_from_slice(&13u32.to_be_bytes());
        expected.extend_from_slice(b"alice");
        expected.extend_from_slice(b"correct horse");
        expected.push(1);
        assert_eq!(peer.outgoing, expected);
    }

    #[test]
    fn vnc_response_reverses_the_key_bits_and_encrypts_both_blocks() {
        let key: [u8; 8] = [0x13, 0x34, 0x57, 0x79, 0x9b, 0xbc, 0xdf, 0xf1];
        let password = key.map(u8::reverse_bits);
        let plain = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
        let challenge = std::array::from_fn(|i| plain[i % 8]);
        let encrypted = [0x85, 0xe8, 0x13, 0x54, 0x0f, 0x0a, 0xb4, 0x05];
        assert_eq!(&response(&password, challenge)[..8], &encrypted);
        assert_eq!(&response(&password, challenge)[8..], &encrypted);
    }
}
