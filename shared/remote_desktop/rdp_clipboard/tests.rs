#[cfg(test)]
mod tests {
    use super::*;

    fn offer_image(backend: &mut ClipboardBackend, image: ClipboardImage) {
        backend.image_send_gate.set_enabled(true);
        let epoch = backend.image_send_gate.enabled_epoch().unwrap();
        assert!(backend.offer_local_image(image, epoch));
    }

    #[test]
    fn mixed_file_offers_keep_images_and_a_single_photo_is_also_requested() {
        let mut backend = ClipboardBackend::new(true, true, 1024);
        backend.on_remote_file_list(&[
            FileDescriptor::new("photo.PNG"),
            FileDescriptor::new("picture.webp"),
            FileDescriptor::new("notes.txt"),
        ], None);
        assert_eq!(backend.remote_file_offer().1, 3);
        assert!(backend.take_remote_file_request().is_none());

        backend.on_remote_file_list(&[FileDescriptor::new("photo.JPG")], None);
        assert_eq!(backend.remote_file_offer().1, 1);
        assert!(backend.receiving_image());
        assert!(backend.remote_download_progress().is_none());
        assert_eq!(backend.take_remote_file_request().unwrap().flags, FileContentsFlags::SIZE);
    }

    #[test]
    fn only_successful_requested_image_replies_report_image_progress() {
        let mut backend = ClipboardBackend::new(true, true, 1024);
        backend.set_local_text("fixture text".into());
        backend.on_format_data_request(FormatDataRequest { format: ClipboardFormatId::CF_UNICODETEXT });
        let (text, is_image) = backend.take_reply().unwrap();
        assert!(!text.is_error() && !is_image);
        backend.on_format_data_request(FormatDataRequest { format: png_format().id() });
        let (missing, is_image) = backend.take_reply().unwrap();
        assert!(missing.is_error() && !is_image);
        offer_image(&mut backend, super::super::clipboard_image::ClipboardImage {
            width: 1, height: 1, rgba: vec![1, 2, 3, 255],
        });
        for format in [png_format().id(), ClipboardFormatId::CF_DIB, ClipboardFormatId::CF_DIBV5] {
            backend.on_format_data_request(FormatDataRequest { format });
            let (reply, is_image) = backend.take_reply().unwrap();
            assert!(!reply.is_error() && is_image);
            assert!(backend.take_reply().is_none());
        }
    }

    #[test]
    fn rejected_list_denies_subsequent_requests_until_an_accepted_copy_or_new_session() {
        use ironrdp::{cliprdr::CliprdrClient, core::encode_vec, svc::SvcProcessor};

        let send = |client: &mut CliprdrClient, pdu: ClipboardPdu<'_>| {
            client.process(&encode_vec(&pdu).unwrap()).unwrap();
        };
        let start = || {
            let mut client = CliprdrClient::new(Box::new(ClipboardBackend::new(false, true, 1024)));
            client.initiate_copy(&[]).unwrap();
            send(&mut client, ClipboardPdu::FormatListResponse(FormatListResponse::Ok));
            client
        };
        let image = ClipboardImage { width: 1, height: 1, rgba: vec![4, 5, 6, 255] };
        let mut client = start();
        for accepted in [false, true] {
            offer_image(client.downcast_backend_mut::<ClipboardBackend>().unwrap(), image.clone());
            client.initiate_copy(&image_formats()).unwrap();
            let ack = if accepted { FormatListResponse::Ok } else { FormatListResponse::Fail };
            send(&mut client, ClipboardPdu::FormatListResponse(ack));
            send(&mut client, ClipboardPdu::FormatDataRequest(FormatDataRequest { format: PNG_FORMAT }));
            let backend = client.downcast_backend_mut::<ClipboardBackend>().unwrap();
            assert!(backend.ready);
            let (reply, sending) = backend.take_reply().unwrap();
            assert_eq!(sending, accepted);
            if accepted {
                assert_eq!(decode_photo(reply.data(), image::ImageFormat::Png, 1024).unwrap(), image);
            } else {
                assert!(reply.is_error() && reply.data().is_empty());
            }
        }

        let backend = client.downcast_backend_mut::<ClipboardBackend>().unwrap();
        backend.set_local_text("rejected".into());
        backend.on_format_list_response(false);
        let request = || FormatDataRequest { format: ClipboardFormatId::CF_UNICODETEXT };
        backend.on_format_data_request(request());
        assert!(backend.take_reply().unwrap().0.is_error());

        let mut fresh = start();
        let backend = fresh.downcast_backend_mut::<ClipboardBackend>().unwrap();
        backend.set_local_text("reconnected".into());
        backend.on_format_data_request(request());
        assert_eq!(backend.take_reply().unwrap().0.to_unicode_string().unwrap(), "reconnected");
    }

    #[test]
    fn rejected_list_refuses_file_bytes_without_discarding_locked_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("shared.txt");
        fs::write(&file, b"sample").unwrap();
        let mut backend = ClipboardBackend::new(false, true, 1024);
        backend.set_local_files(shared_file_descriptors(&[file]).0);
        backend.on_lock(LockDataId(1));
        for accepted in [false, true] {
            backend.on_format_list_response(accepted);
            backend.on_file_contents_request(FileContentsRequest {
                stream_id: 3, index: 0, flags: FileContentsFlags::RANGE,
                position: 0, requested_size: 6, data_id: Some(1),
            });
            let reply = backend.take_file_response().unwrap();
            assert_eq!(reply.stream_id(), 3);
            assert_eq!(reply.is_error(), !accepted);
            assert_eq!(reply.data(), if accepted { &b"sample"[..] } else { &[] });
        }
    }

    #[test]
    fn disabling_outbound_images_retires_offers_and_prepared_replies() {
        let mut backend = ClipboardBackend::new(true, true, 1024);
        let gate = backend.image_send_gate.clone();
        let image = ClipboardImage { width: 1, height: 1, rgba: vec![1, 2, 3, 255] };
        assert!(gate.enabled_epoch().is_none());
        offer_image(&mut backend, image.clone());
        let previous = gate.enabled_epoch().unwrap();
        assert!(!gate.set_enabled(true));
        assert!(gate.accepts(previous));

        let request = |backend: &mut ClipboardBackend| {
            backend.on_format_data_request(FormatDataRequest { format: png_format().id() });
        };
        request(&mut backend);
        assert!(gate.set_enabled(false));
        assert!(!gate.accepts(previous));
        assert!(gate.set_enabled(true));
        assert!(!gate.accepts(previous));
        let fresh = gate.enabled_epoch().unwrap();
        let (reply, image_reply) = backend.take_reply().unwrap();
        assert!(reply.is_error() && !image_reply);

        request(&mut backend);
        let (reply, image_reply) = backend.take_reply().unwrap();
        assert!(reply.is_error() && !image_reply);
        assert!(!backend.offer_local_image(image.clone(), previous));
        assert!(backend.offer_local_image(image.clone(), fresh));
        request(&mut backend);
        let (reply, image_reply) = backend.take_reply().unwrap();
        assert!(!reply.is_error() && image_reply);
        assert_eq!(decode_photo(reply.data(), image::ImageFormat::Png, 1024).unwrap(), image);

        gate.set_enabled(false);
        backend.set_local_text("text remains independent".into());
        backend.on_format_data_request(FormatDataRequest { format: ClipboardFormatId::CF_UNICODETEXT });
        let (reply, image_reply) = backend.take_reply().unwrap();
        assert_eq!(reply.to_unicode_string().unwrap(), "text remains independent");
        assert!(!image_reply);
    }

    #[test]
    fn receive_popup_state_tracks_image_requests_and_not_text_or_superseded_data() {
        let mut backend = ClipboardBackend::new(true, true, 1024);
        backend.on_remote_copy(&[png_format()]);
        assert!(!backend.receiving_image());
        assert_eq!(backend.request_format(), Some(png_format().id()));
        assert!(backend.receiving_image());
        backend.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]);
        assert!(!backend.receiving_image());
        backend.on_format_data_response(FormatDataResponse::new_error());
        assert_eq!(backend.request_format(), Some(ClipboardFormatId::CF_UNICODETEXT));
        assert!(!backend.receiving_image());
    }

    #[test]
    fn remote_file_names_cannot_escape_the_selected_folder() {
        for name in ["../outside", r"..\outside", "C:outside", "NUL.txt"] {
            assert_eq!(safe_remote_filename(name), None);
        }
        assert_eq!(
            safe_remote_filename("report.txt").as_deref(),
            Some("report.txt")
        );
    }

    #[test]
    fn replacement_file_offer_changes_revision_even_with_the_same_count() {
        let mut backend = ClipboardBackend::new(true, false, 0);
        backend.on_remote_file_list(&[FileDescriptor::new("first.txt")], None);
        let first = backend.remote_file_offer();
        backend.on_remote_copy(&[]);
        assert_eq!(backend.remote_file_offer().1, 0);
        backend.on_remote_file_list(&[FileDescriptor::new("second.txt")], None);
        let second = backend.remote_file_offer();
        assert_eq!(first.1, 1);
        assert_eq!(second.1, 1);
        assert_ne!(first.0, second.0);
    }

    #[test]
    fn failed_request_can_be_followed_by_a_new_offer() {
        let mut backend = ClipboardBackend::new(
            true,
            false,
            crate::remote_desktop::clipboard_image::MAX_BYTES,
        );
        let formats = [ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)];
        backend.on_remote_copy(&formats);
        assert_eq!(
            backend.request_format(),
            Some(ClipboardFormatId::CF_UNICODETEXT)
        );
        backend.cancel_request();
        backend.on_remote_copy(&formats);
        assert_eq!(
            backend.request_format(),
            Some(ClipboardFormatId::CF_UNICODETEXT)
        );
    }

    #[test]
    fn newer_offer_invalidates_in_flight_clipboard_text() {
        let mut backend = ClipboardBackend {
            receive_enabled: true,
            ..Default::default()
        };
        let formats = [ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)];
        backend.on_remote_copy(&formats);
        assert_eq!(
            backend.request_format(),
            Some(ClipboardFormatId::CF_UNICODETEXT)
        );
        backend.on_remote_copy(&[]);
        backend.on_format_data_response(FormatDataResponse::new_unicode_string("stale"));
        assert!(backend.received.is_none());

        backend.on_remote_copy(&formats);
        assert_eq!(
            backend.request_format(),
            Some(ClipboardFormatId::CF_UNICODETEXT)
        );
        backend.on_format_data_response(FormatDataResponse::new_unicode_string("hello ✓"));
        assert_eq!(backend.received.as_deref(), Some("hello ✓"));
    }

    #[test]
    fn rejected_image_format_falls_back_to_text_from_same_offer() {
        let mut backend = ClipboardBackend::new(
            true,
            false,
            crate::remote_desktop::clipboard_image::MAX_BYTES,
        );
        let formats = [
            ClipboardFormat::new(ClipboardFormatId::CF_DIBV5),
            ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
        ];
        backend.on_remote_copy(&formats);

        assert_eq!(backend.request_format(), Some(ClipboardFormatId::CF_DIBV5));
        backend.on_format_data_response(FormatDataResponse::new_error());

        assert_eq!(
            backend.request_format(),
            Some(ClipboardFormatId::CF_UNICODETEXT)
        );
        backend.on_format_data_response(FormatDataResponse::new_unicode_string("fallback ✓"));
        assert_eq!(backend.received.as_deref(), Some("fallback ✓"));
        assert_eq!(backend.request_format(), None);
    }

    #[test]
    fn mixed_png_and_file_offer_keeps_both_available() {
        let mut backend = ClipboardBackend::new(true, true, 4096);
        let files = ClipboardFormat {
            id: ClipboardFormatId(0xc401),
            name: Some(ClipboardFormatName::FILE_LIST),
        };
        backend.on_remote_copy(&[png_format(), files]);
        assert_eq!(backend.request_format(), Some(ClipboardFormatId(0xc401)));
        backend.on_remote_file_list(&[FileDescriptor::new("notes.txt")], None);
        assert_eq!(backend.remote_file_offer().1, 1);
        assert_eq!(backend.request_format(), Some(PNG_FORMAT));
    }

    #[test]
    fn registered_png_round_trips_with_a_remote_format_id() {
        let mut backend = ClipboardBackend::new(true, true, 4096);
        let image = super::super::clipboard_image::ClipboardImage {
            width: 1, height: 1, rgba: vec![255, 0, 0, 128],
        };
        offer_image(&mut backend, image.clone());
        backend.on_format_data_request(FormatDataRequest { format: PNG_FORMAT });
        let png = backend.take_reply().unwrap().0;
        assert!(!png.is_error());

        let mut remote = png_format();
        remote.id = ClipboardFormatId(0xc400);
        backend.on_remote_copy(&[remote]);
        assert_eq!(backend.request_format(), Some(ClipboardFormatId(0xc400)));
        backend.on_format_data_response(png);
        assert_eq!(backend.received_image, Some(image));
    }

    // Exercise IronRDP's real CLIPRDR negotiation and SVC chunks in memory.
    // No native clipboard, remote account or network connection is involved.
    #[test]
    fn delayed_rendering_serves_multi_chunk_images_in_each_advertised_format() {
        use ironrdp::{
            cliprdr::{CliprdrClient, CliprdrServer},
            svc::{StaticVirtualChannel, SvcMessage},
        };

        fn deliver(
            messages: impl Into<Vec<SvcMessage>>,
            to: &mut StaticVirtualChannel,
        ) -> Vec<SvcMessage> {
            let mut replies = Vec::new();
            for chunk in StaticVirtualChannel::chunkify(messages.into()).unwrap() {
                replies.extend(to.process(chunk.filled()).unwrap());
            }
            replies
        }

        let mut client = StaticVirtualChannel::new(CliprdrClient::new(Box::new(
            ClipboardBackend::new(false, true, 65536),
        )));
        let mut peer = StaticVirtualChannel::new(CliprdrServer::new(Box::new(
            ClipboardBackend::new(true, false, 65536),
        )));
        assert!(deliver(peer.start().unwrap(), &mut client).is_empty());
        let channel = client.channel_processor_downcast_mut::<CliprdrClient>().unwrap();
        assert!(channel.downcast_backend_mut::<ClipboardBackend>().unwrap().take_initial_format_list());
        let ack = deliver(channel.initiate_copy(&[]).unwrap(), &mut peer);
        deliver(ack, &mut client);

        // Odd width also exercises row padding in the 24-bit DIB.
        let source = ClipboardImage {
            width: 63,
            height: 64,
            rgba: (0..63_u32 * 64).flat_map(|i| {
                let x = i.wrapping_mul(0x9e37_79b9).to_be_bytes();
                [x[0], x[1], x[2], 255]
            }).collect(),
        };
        for format in [ClipboardFormatId::CF_DIB, ClipboardFormatId::CF_DIBV5, PNG_FORMAT] {
            let channel = client.channel_processor_downcast_mut::<CliprdrClient>().unwrap();
            let backend = channel.downcast_backend_mut::<ClipboardBackend>().unwrap();
            assert!(backend.ready);
            offer_image(backend, source.clone());
            let ack = deliver(channel.initiate_copy(&image_formats()).unwrap(), &mut peer);
            deliver(ack, &mut client);

            let server = peer.channel_processor_downcast_mut::<CliprdrServer>().unwrap();
            let backend = server.downcast_backend_mut::<ClipboardBackend>().unwrap();
            backend.offered.retain(|id| *id == format);
            assert_eq!(backend.request_format(), Some(format));
            assert!(deliver(server.initiate_paste(format).unwrap(), &mut client).is_empty());

            let channel = client.channel_processor_downcast_mut::<CliprdrClient>().unwrap();
            let backend = channel.downcast_backend_mut::<ClipboardBackend>().unwrap();
            let (reply, image) = backend.take_reply().unwrap();
            assert!(image && !reply.is_error() && reply.data().len() > 1600);
            deliver(channel.submit_format_data(reply).unwrap(), &mut peer);
            let server = peer.channel_processor_downcast_mut::<CliprdrServer>().unwrap();
            let backend = server.downcast_backend_mut::<ClipboardBackend>().unwrap();
            assert_eq!(backend.received_image.take().as_ref(), Some(&source));
            assert_eq!(backend.request_format(), None);
        }
    }

    #[test]
    fn dib_replies_have_expected_headers_and_pixels() {
        let image = super::super::clipboard_image::ClipboardImage {
            width: 3,
            height: 2,
            rgba: vec![
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
                21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
            ],
        };
        let mut backend = ClipboardBackend::new(false, true, 4096);
        offer_image(&mut backend, image);

        backend.on_format_data_request(FormatDataRequest { format: ClipboardFormatId::CF_DIB });
        let reply = backend.take_reply().unwrap().0;
        assert!(!reply.is_error());
        let dib = reply.data();
        // BITMAPINFOHEADER: 3 × 2, positive height, 24 bits, BI_RGB, 2 × 12-byte rows.
        assert_eq!(&dib[..24], &[
            40, 0, 0, 0, 3, 0, 0, 0, 2, 0, 0, 0, 1, 0, 24, 0,
            0, 0, 0, 0, 24, 0, 0, 0,
        ]);
        assert_eq!(&dib[24..40], &[0; 16]);
        assert_eq!(&dib[40..], &[
            23, 22, 21, 27, 26, 25, 31, 30, 29, 0, 0, 0,
            3, 2, 1, 7, 6, 5, 11, 10, 9, 0, 0, 0,
        ]);

        backend.on_format_data_request(FormatDataRequest { format: ClipboardFormatId::CF_DIBV5 });
        let reply = backend.take_reply().unwrap().0;
        assert!(!reply.is_error());
        let dib = reply.data();
        // BITMAPV5HEADER: 3 × 2, negative height, 32 bits, BI_BITFIELDS, no row padding.
        assert_eq!(&dib[..24], &[
            124, 0, 0, 0, 3, 0, 0, 0, 254, 255, 255, 255, 1, 0, 32, 0,
            3, 0, 0, 0, 24, 0, 0, 0,
        ]);
        assert_eq!(&dib[40..56], &[
            0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 255,
        ]);
        assert_eq!(&dib[124..], &[
            3, 2, 1, 4, 7, 6, 5, 8, 11, 10, 9, 12,
            23, 22, 21, 24, 27, 26, 25, 28, 31, 30, 29, 32,
        ]);
    }

    #[test]
    fn replacing_shared_files_with_text_or_an_image_revokes_the_old_file_offer() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("shared.txt");
        std::fs::write(&file, b"private content").unwrap();
        let mut backend = ClipboardBackend {
            local_files: shared_file_descriptors(&[file]).0,
            ..Default::default()
        };

        backend.set_local_text("new clipboard text".into());
        assert!(backend.local_files.is_empty());
        assert_eq!(backend.local_text.as_deref(), Some("new clipboard text"));

        let next = directory.path().join("next.txt");
        fs::write(&next, b"next").unwrap();
        backend.set_local_files(shared_file_descriptors(&[next]).0);
        let image = super::super::clipboard_image::ClipboardImage { width: 1, height: 1, rgba: vec![1, 2, 3, 255] };
        offer_image(&mut backend, image.clone());
        assert!(backend.local_files.is_empty());
        assert!(backend.local_text.is_none());
        assert_eq!(backend.local_image.as_ref().map(|(image, _)| image), Some(&image));
    }

    #[test]
    fn shared_file_requests_serve_bounded_ranges_and_reject_bad_indexes() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("source.txt");
        std::fs::write(&file, b"remote clipboard file").unwrap();
        let (paths, descriptors) = shared_file_descriptors(std::slice::from_ref(&file));
        assert_eq!(paths.len(), 1);
        assert_eq!(descriptors.len(), 1);
        assert_eq!(descriptors[0].name, "source.txt");

        let response = file_contents_response(
            &paths,
            FileContentsRequest {
                stream_id: 7,
                index: 0,
                flags: FileContentsFlags::RANGE,
                position: 7,
                requested_size: 9,
                data_id: None,
            },
        );
        assert!(!response.is_error());
        assert_eq!(response.data(), b"clipboard");

        let invalid = file_contents_response(
            &paths,
            FileContentsRequest {
                stream_id: 8,
                index: 1,
                flags: FileContentsFlags::RANGE,
                position: 0,
                requested_size: 4,
                data_id: None,
            },
        );
        assert!(invalid.is_error());
    }

    #[test]
    fn stalled_download_discards_partial_output_and_allows_retry() {
        let directory = tempfile::tempdir().unwrap();
        let mut backend = ClipboardBackend::new(true, true, 1024);
        backend.on_remote_file_list(&[FileDescriptor::new("file.txt")], None);
        backend.start_remote_download(directory.path().to_path_buf());
        assert!(backend.take_remote_file_request().is_some());
        let path = directory.path().join("file.txt");
        assert!(path.exists());

        backend.remote_file_deadline = Some(Instant::now());
        assert!(backend.take_remote_file_request().is_none());
        assert!(backend.remote_download_progress().is_none());
        assert!(!path.exists());

        backend.start_remote_download(directory.path().to_path_buf());
        assert!(backend.take_remote_file_request().is_some());
    }

    #[test]
    fn changing_an_offered_file_invalidates_reads() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file.txt");
        fs::write(&path, b"original").unwrap();
        let (files, _) = shared_file_descriptors(std::slice::from_ref(&path));
        fs::write(path, b"updated content").unwrap();
        let response = file_contents_response(&files, FileContentsRequest {
            stream_id: 1,
            index: 0,
            flags: FileContentsFlags::RANGE,
            position: 0,
            requested_size: 8,
            data_id: None,
        });
        assert!(response.is_error());
    }

    #[test]
    fn dropping_backend_removes_incomplete_remote_download() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("partial.bin");
        let mut file = File::create(&path).unwrap();
        file.write_all(b"partial").unwrap();
        let backend = ClipboardBackend {
            active_remote_download: Some(RemoteDownload {
                stream_id: 1,
                index: 0,
                data_id: None,
                path: path.clone(),
                file: Some(file),
                size: Some(100),
                position: 7,
                completed: false,
                photo: None,
            }),
            ..Default::default()
        };

        drop(backend);
        assert!(!path.exists());
    }

    #[test]
    fn remote_download_exposes_current_file_progress() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("partial.bin");
        let mut file = File::create(&path).unwrap();
        file.write_all(b"partial").unwrap();
        let backend = ClipboardBackend {
            remote_files: vec![FileDescriptor::new("remote.bin").with_file_size(100)],
            active_remote_download: Some(RemoteDownload {
                stream_id: 1,
                index: 0,
                data_id: None,
                path,
                file: Some(file),
                size: Some(100),
                position: 7,
                completed: false,
                photo: None,
            }),
            remote_download_total: 1,
            ..Default::default()
        };
        let progress = backend.remote_download_progress().unwrap();
        assert_eq!(progress.name, "remote.bin");
        assert_eq!((progress.completed, progress.total), (0, 1));
        assert_eq!((progress.bytes, progress.size), (7, Some(100)));
    }

    #[test]
    fn shared_file_list_includes_images_and_skips_directories() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("source.png");
        std::fs::write(&file, b"data").unwrap();
        let (paths, descriptors) = shared_file_descriptors(&[
            directory.path().to_path_buf(),
            file,
        ]);
        assert_eq!(paths.len(), 1);
        assert_eq!(descriptors.len(), 1);

        let response = file_contents_response(
            &paths,
            FileContentsRequest {
                stream_id: 9,
                index: 0,
                flags: FileContentsFlags::RANGE,
                position: 0,
                requested_size: (MAX_FILE_CHUNK + 1) as u32,
                data_id: None,
            },
        );
        assert!(response.is_error());
    }

    #[test]
    fn locked_remote_paste_keeps_the_original_local_file_list() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.txt");
        let replacement = directory.path().join("replacement.txt");
        std::fs::write(&original, b"original").unwrap();
        std::fs::write(&replacement, b"replacement").unwrap();
        let mut backend = ClipboardBackend::new(true, true, 1024);
        backend.local_files = shared_file_descriptors(&[original]).0;
        backend.on_lock(LockDataId(4));
        backend.local_files = shared_file_descriptors(&[replacement]).0;

        backend.on_file_contents_request(FileContentsRequest {
            stream_id: 12,
            index: 0,
            flags: FileContentsFlags::RANGE,
            position: 0,
            requested_size: 8,
            data_id: Some(4),
        });

        let response = backend.take_file_response().unwrap();
        assert!(!response.is_error());
        assert_eq!(response.data(), b"original");
    }
}
