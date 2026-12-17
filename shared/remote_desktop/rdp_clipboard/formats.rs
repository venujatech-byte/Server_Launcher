const PNG_FORMAT: ClipboardFormatId = ClipboardFormatId(0xc102);

fn png_format() -> ClipboardFormat {
    ClipboardFormat { id: PNG_FORMAT, name: Some(ClipboardFormatName::new_static("PNG")) }
}

pub(super) fn image_formats() -> [ClipboardFormat; 3] {
    [
        png_format(),
        ClipboardFormat::new(ClipboardFormatId::CF_DIB),
        ClipboardFormat::new(ClipboardFormatId::CF_DIBV5),
    ]
}

impl CliprdrBackend for ClipboardBackend {
    fn temporary_directory(&self) -> &str {
        ""
    }
    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
            | if self.receive_enabled || self.share_files_enabled {
                ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
                    | ClipboardGeneralCapabilityFlags::CAN_LOCK_CLIPDATA
            } else {
                ClipboardGeneralCapabilityFlags::empty()
            }
    }
    fn on_ready(&mut self) {
        self.ready = true;
        #[cfg(debug_assertions)]
        trace(format_args!("channel ready"));
    }
    fn on_format_list_response(&mut self, ok: bool) {
        // MS-RDPECLIP 3.1.5.2.4 governs subsequent requests in channel order.
        // Do not erase a newer local offer while its own response is in flight.
        self.format_list_rejected = !ok;
        #[cfg(debug_assertions)]
        trace(format_args!("format-list accepted={ok}"));
    }
    fn on_request_format_list(&mut self) {
        self.initial_format_list_requested = true;
    }
    fn on_process_negotiated_capabilities(&mut self, _: ClipboardGeneralCapabilityFlags) {}
    fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
        if self.active_remote_download.as_ref().is_some_and(|active| active.photo.is_some()) {
            self.cancel_remote_download("");
        }
        self.superseded = self.pending.is_some();
        self.received = None;
        self.received_image = None;
        self.remote_offer_revision = self.remote_offer_revision.wrapping_add(1);
        self.remote_files.clear();
        self.remote_file_data_id = None;
        self.offered.clear();
        self.remote_png = None;
        if self.receive_enabled {
            // Keep file actions available even if the server also offers a usable bitmap.
            if let Some(file_list) = formats.iter().find(|format| {
                format.name() == Some(&ClipboardFormatName::FILE_LIST)
            }) {
                self.offered.push_back(file_list.id());
            }
            if self.image_receive_enabled() {
                self.remote_png = formats.iter().find(|format| {
                    format.id().0 >= 0xc000
                        && format.name().is_some_and(|name| name.value().eq_ignore_ascii_case("PNG"))
                }).map(ClipboardFormat::id);
                self.offered.extend(self.remote_png);
            }
            self.offered.extend(
                [
                    ClipboardFormatId::CF_DIBV5,
                    ClipboardFormatId::CF_DIB,
                    ClipboardFormatId::CF_UNICODETEXT,
                ]
                .into_iter()
                .filter(|preferred| {
                    (*preferred == ClipboardFormatId::CF_UNICODETEXT || self.image_gate.as_ref().is_none_or(|gate| {
                        gate.load(std::sync::atomic::Ordering::Acquire)
                    })) && formats.iter().any(|format| format.id() == *preferred)
                }),
            );
        }
    }
    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        if self.format_list_rejected {
            self.reply = Some(FormatDataResponse::new_error());
            self.reply_image_epoch = None;
            return;
        }
        let image = self.local_image.as_ref().filter(|(_, epoch)| self.image_send_gate.accepts(*epoch));
        self.reply = Some(match (&self.local_text, image) {
            (_, Some((image, _))) if request.format == PNG_FORMAT => {
                super::vnc_clipboard::encode_png(image, self.max_image_bytes, self.max_image_bytes)
                    .map(FormatDataResponse::new_data).unwrap_or_else(|_| FormatDataResponse::new_error())
            }
            (Some(text), _) if request.format == ClipboardFormatId::CF_UNICODETEXT => {
                FormatDataResponse::new_unicode_string(text)
            }
            (_, Some((image, _))) if request.format == ClipboardFormatId::CF_DIBV5 => {
                super::clipboard_image::encode_dibv5_with_limit(image, self.max_image_bytes)
                    .map(FormatDataResponse::new_data).unwrap_or_else(|_| FormatDataResponse::new_error())
            }
            (_, Some((image, _))) if request.format == ClipboardFormatId::CF_DIB => {
                super::clipboard_image::encode_dib_with_limit(image, self.max_image_bytes)
                    .map(FormatDataResponse::new_data).unwrap_or_else(|_| FormatDataResponse::new_error())
            }
            _ => FormatDataResponse::new_error(),
        });
        self.reply_image_epoch = if matches!(
            request.format, PNG_FORMAT | ClipboardFormatId::CF_DIB | ClipboardFormatId::CF_DIBV5
        ) && self.reply.as_ref().is_some_and(|reply| !reply.is_error()) {
            image.map(|(_, epoch)| *epoch)
        } else {
            None
        };
        #[cfg(debug_assertions)]
        if let Some(reply) = &self.reply {
            if matches!(request.format, PNG_FORMAT | ClipboardFormatId::CF_DIB | ClipboardFormatId::CF_DIBV5) {
                trace(format_args!("image request format={} reply_bytes={} error={}",
                    request.format.0, reply.data().len(), reply.is_error()));
            }
        }
    }
    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        let Some(format) = self.pending.take() else {
            return;
        };
        if self.superseded || response.is_error() {
            return;
        }
        if Some(format) == self.remote_png && self.image_receive_enabled() {
            self.received_image = decode_photo(response.data(), image::ImageFormat::Png, self.max_image_bytes).ok();
            if self.received_image.is_some() {
                self.offered.clear();
            }
            return;
        }
        match format {
            ClipboardFormatId::CF_UNICODETEXT
                if response.data().len() <= super::vnc::CLIPBOARD_LIMIT =>
            {
                self.received = response.to_unicode_string().ok();
                if self.received.is_some() {
                    self.offered.clear();
                }
            }
            ClipboardFormatId::CF_DIB | ClipboardFormatId::CF_DIBV5
                if self.image_receive_enabled() && response.data().len() <= self.max_image_bytes =>
            {
                self.received_image = super::clipboard_image::decode_dib_with_limit(
                    response.data(),
                    self.max_image_bytes,
                )
                .ok();
                if self.received_image.is_some() {
                    self.offered.clear();
                }
            }
            _ => {}
        }
    }
    fn on_file_contents_request(&mut self, request: FileContentsRequest) {
        if self.file_responses.len() < 16 {
            if self.format_list_rejected {
                self.file_responses.push_back(FileContentsResponse::new_error(request.stream_id));
                return;
            }
            let files = request
                .data_id
                .and_then(|id| self.locked_files.get(&id).map(Vec::as_slice))
                .unwrap_or_else(|| {
                    if request.data_id.is_none() {
                        self.local_files.as_slice()
                    } else {
                        &[]
                    }
                });
            self.file_responses.push_back(file_contents_response(files, request));
        }
    }
    fn on_file_contents_response(&mut self, response: FileContentsResponse<'_>) {
        self.handle_remote_file_response(response);
    }
    fn on_lock(&mut self, data_id: LockDataId) {
        if self.locked_files.len() < 16 || self.locked_files.contains_key(&data_id.0) {
            self.locked_files.insert(data_id.0, self.local_files.clone());
        }
    }
    fn on_unlock(&mut self, data_id: LockDataId) {
        self.locked_files.remove(&data_id.0);
    }

    fn on_remote_file_list(&mut self, files: &[FileDescriptor], clip_data_id: Option<u32>) {
        if self.superseded {
            self.pending = None;
            self.superseded = false;
            return;
        }
        self.remote_offer_revision = self.remote_offer_revision.wrapping_add(1);
        self.remote_files = files.iter().take(MAX_SHARED_FILES).cloned().collect();
        self.remote_file_data_id = clip_data_id;
        self.pending = None;
        // A file offer can coexist with a bitmap or text from the same clipboard revision.
        if self.image_receive_enabled() && self.active_remote_download.is_none() {
            if let [file] = self.remote_files.as_slice() {
                if file.attributes.is_some_and(|attributes| attributes.contains(ClipboardFileAttributes::DIRECTORY)) {
                    return;
                }
                if let Some(format) = safe_remote_filename(&file.name)
                    .and_then(|name| photo_format(std::path::Path::new(&name)))
                {
                    self.active_remote_download = Some(RemoteDownload {
                        stream_id: 0,
                        index: 0,
                        data_id: clip_data_id,
                        path: PathBuf::new(),
                        file: None,
                        size: None,
                        position: 0,
                        completed: false,
                        photo: Some((format, Vec::new())),
                    });
                    self.queue_remote_file_request(FileContentsFlags::SIZE, 0, 8);
                }
            }
        }
    }
}

pub(super) fn shared_file_descriptors(paths: &[PathBuf]) -> (Vec<Arc<SharedFile>>, Vec<FileDescriptor>) {
    let mut shared_paths = Vec::new();
    let mut descriptors = Vec::new();
    for path in paths.iter().take(MAX_SHARED_FILES) {
        if !fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        let Ok(file) = File::open(path) else {
            continue;
        };
        let Ok(metadata) = file.metadata() else {
            continue;
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > u64::from(u32::MAX) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.is_empty() || name.contains('\0') || name.encode_utf16().count() > 259 {
            continue;
        }
        shared_paths.push(Arc::new(SharedFile {
            file: Mutex::new(file),
            len: metadata.len(),
            modified,
        }));
        descriptors.push(
            FileDescriptor::new(name)
                .with_file_size(metadata.len())
                .with_attributes(ClipboardFileAttributes::NORMAL),
        );
    }
    (shared_paths, descriptors)
}

pub(super) fn file_contents_response(
    paths: &[Arc<SharedFile>],
    request: FileContentsRequest,
) -> FileContentsResponse<'static> {
    let error = || FileContentsResponse::new_error(request.stream_id);
    if request.flags.validate().is_err() {
        return error();
    }
    let Some(shared) = usize::try_from(request.index)
        .ok()
        .and_then(|index| paths.get(index))
    else {
        return error();
    };
    let Ok(mut file) = shared.file.lock() else {
        return error();
    };
    if !shared.unchanged(&file) {
        return error();
    }
    if request.flags == FileContentsFlags::SIZE {
        return FileContentsResponse::new_size_response(request.stream_id, shared.len);
    }
    if request.flags != FileContentsFlags::RANGE
        || request.requested_size as usize > MAX_FILE_CHUNK
    {
        return error();
    }
    if file.seek(SeekFrom::Start(request.position)).is_err() {
        return error();
    }
    let available = shared.len.saturating_sub(request.position);
    let length = (request.requested_size as u64).min(available) as usize;
    let mut data = vec![0; length];
    if file.read_exact(&mut data).is_err() || !shared.unchanged(&file) {
        return error();
    }
    FileContentsResponse::new_data_response(request.stream_id, data)
}

fn safe_remote_filename(name: &str) -> Option<String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > 240
        || name
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return None;
    }
    let device = name
        .split('.')
        .next()
        .unwrap_or(name)
        .to_ascii_uppercase();
    if matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5"
            | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4"
            | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    ) {
        return None;
    }
    Some(name.to_owned())
}
