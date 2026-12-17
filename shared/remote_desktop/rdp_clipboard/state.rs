const MAX_SHARED_FILES: usize = 256;
const MAX_FILE_CHUNK: usize = 1024 * 1024;
const MAX_REMOTE_FILE_SIZE: u64 = u32::MAX as u64;
const FILE_RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) struct SharedFile {
    file: Mutex<File>,
    len: u64,
    modified: SystemTime,
}

impl SharedFile {
    fn unchanged(&self, file: &File) -> bool {
        file.metadata().is_ok_and(|meta| {
            meta.is_file() && meta.len() == self.len && meta.modified().ok() == Some(self.modified)
        })
    }
}

struct RemoteDownload {
    stream_id: u32,
    index: i32,
    data_id: Option<u32>,
    path: PathBuf,
    file: Option<File>,
    size: Option<u64>,
    position: u64,
    completed: bool,
    photo: Option<(image::ImageFormat, Vec<u8>)>,
}

#[derive(Clone, Debug)]
pub(crate) struct RemoteDownloadProgress {
    pub completed: usize,
    pub total: usize,
    pub name: String,
    pub bytes: u64,
    pub size: Option<u64>,
}

impl Drop for RemoteDownload {
    fn drop(&mut self) {
        if !self.completed && self.photo.is_none() {
            drop(self.file.take());
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Default)]
pub(super) struct ClipboardBackend {
    initial_format_list_requested: bool,
    format_list_rejected: bool,
    pub(super) ready: bool,
    offered: VecDeque<ClipboardFormatId>,
    remote_png: Option<ClipboardFormatId>,
    pub(super) receive_enabled: bool,
    share_files_enabled: bool,
    max_image_bytes: usize,
    image_gate: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(super) local_text: Option<String>,
    image_send_gate: Arc<ImageSendGate>,
    local_image: Option<(ClipboardImage, ImageSendEpoch)>,
    reply: Option<OwnedFormatDataResponse>,
    reply_image_epoch: Option<ImageSendEpoch>,
    pending: Option<ClipboardFormatId>,
    superseded: bool,
    pub(super) received: Option<String>,
    pub(super) received_image: Option<super::clipboard_image::ClipboardImage>,
    local_files: Vec<Arc<SharedFile>>,
    locked_files: HashMap<u32, Vec<Arc<SharedFile>>>,
    file_responses: VecDeque<FileContentsResponse<'static>>,
    remote_files: Vec<FileDescriptor>,
    remote_offer_revision: u64,
    remote_file_data_id: Option<u32>,
    remote_download_queue: VecDeque<(i32, PathBuf, Option<u32>)>,
    active_remote_download: Option<RemoteDownload>,
    remote_file_requests: VecDeque<FileContentsRequest>,
    next_remote_stream_id: u32,
    remote_file_deadline: Option<Instant>,
    completed_remote_files: usize,
    failed_remote_files: usize,
    remote_download_total: usize,
    remote_download_result: Option<String>,
}

impl std::fmt::Debug for ClipboardBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipboardBackend").finish_non_exhaustive()
    }
}

ironrdp::core::impl_as_any!(ClipboardBackend);

impl ClipboardBackend {
    pub(super) fn new(
        receive_enabled: bool,
        share_files_enabled: bool,
        max_image_bytes: usize,
    ) -> Self {
        Self {
            receive_enabled,
            share_files_enabled,
            max_image_bytes,
            ..Default::default()
        }
    }

    pub(super) fn remote_offer_has_non_image(&self) -> bool {
        self.remote_files.iter().filter_map(|file| safe_remote_filename(&file.name))
            .any(|name| !super::clipboard_image::is_image_file(std::path::Path::new(&name)))
    }

    pub(super) fn remote_file_offer(&self) -> (u64, usize) {
        (self.remote_offer_revision, self.remote_file_count())
    }

    pub(super) fn remote_download_progress(&self) -> Option<RemoteDownloadProgress> {
        let active = self.active_remote_download.as_ref()?;
        if active.photo.is_some() {
            return None;
        }
        let descriptor = usize::try_from(active.index)
            .ok()
            .and_then(|index| self.remote_files.get(index));
        Some(RemoteDownloadProgress {
            completed: self.completed_remote_files,
            total: self.remote_download_total,
            name: descriptor
                .and_then(|file| safe_remote_filename(&file.name))
                .unwrap_or_else(|| "remote file".into()),
            bytes: active.position,
            size: active.size.or_else(|| descriptor.and_then(|file| file.file_size)),
        })
    }

    fn remote_file_count(&self) -> usize {
        let mut names = HashSet::new();
        self.remote_files
            .iter()
            .take(MAX_SHARED_FILES)
            .filter(|file| {
                !file.attributes.is_some_and(|attributes| {
                    attributes.contains(ClipboardFileAttributes::DIRECTORY)
                })
            })
            .filter_map(|file| safe_remote_filename(&file.name))
            .filter(|name| names.insert(name.to_ascii_lowercase()))
            .count()
    }

    pub(super) fn take_file_response(&mut self) -> Option<FileContentsResponse<'static>> {
        self.file_responses.pop_front()
    }

    pub(super) fn take_remote_file_request(&mut self) -> Option<FileContentsRequest> {
        if self.remote_file_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            self.cancel_remote_download("The remote clipboard stopped responding.");
        }
        let request = self.remote_file_requests.pop_front()?;
        self.remote_file_deadline = Some(Instant::now() + FILE_RESPONSE_TIMEOUT);
        Some(request)
    }

    pub(super) fn cancel_remote_download(&mut self, reason: &str) {
        if let Some(active) = self.active_remote_download.take() {
            self.remote_download_queue.clear();
            self.remote_file_requests.clear();
            self.remote_file_deadline = None;
            if active.photo.is_none() {
                self.remote_download_result = Some(format!(
                    "{reason} {} completed file(s) kept.",
                    self.completed_remote_files,
                ));
            }
        }
    }

    pub(super) fn take_remote_download_result(&mut self) -> Option<String> {
        self.remote_download_result.take()
    }

    pub(super) fn with_image_gates(
        mut self,
        receive: Arc<std::sync::atomic::AtomicBool>,
        send: Arc<ImageSendGate>,
    ) -> Self {
        self.image_gate = Some(receive);
        self.image_send_gate = send;
        self
    }

    pub(super) fn set_local_text(&mut self, text: String) {
        self.local_files.clear();
        self.local_text = Some(text);
        self.local_image = None;
    }

    pub(super) fn offer_local_image(&mut self, image: ClipboardImage, epoch: ImageSendEpoch) -> bool {
        if !self.image_send_gate.accepts(epoch) {
            return false;
        }
        self.local_files.clear();
        self.local_text = None;
        self.local_image = Some((image, epoch));
        true
    }

    pub(super) fn set_local_files(&mut self, files: Vec<Arc<SharedFile>>) {
        self.local_text = None;
        self.local_image = None;
        self.local_files = files;
    }

    pub(super) fn start_remote_download(&mut self, directory: PathBuf) {
        if self.active_remote_download.is_some() || !self.remote_download_queue.is_empty() {
            self.remote_download_result =
                Some("A remote file transfer is already in progress.".into());
            return;
        }
        self.remote_download_queue.clear();
        self.active_remote_download = None;
        self.remote_file_requests.clear();
        self.completed_remote_files = 0;
        self.failed_remote_files = 0;
        self.remote_download_total = 0;
        self.remote_download_result = None;
        if !directory.is_dir() {
            self.remote_download_result = Some("Choose an existing local folder.".into());
            return;
        }
        let mut names = HashSet::new();
        for (index, file) in self.remote_files.iter().take(MAX_SHARED_FILES).enumerate() {
            if file
                .attributes
                .is_some_and(|attributes| attributes.contains(ClipboardFileAttributes::DIRECTORY))
            {
                continue;
            }
            let Some(name) = safe_remote_filename(&file.name) else {
                self.failed_remote_files += 1;
                continue;
            };
            if !names.insert(name.to_ascii_lowercase()) {
                self.failed_remote_files += 1;
                continue;
            }
            let Ok(index) = i32::try_from(index) else {
                self.failed_remote_files += 1;
                continue;
            };
            self.remote_download_queue.push_back((
                index,
                directory.join(name),
                self.remote_file_data_id,
            ));
        }
        self.remote_download_total = self.remote_download_queue.len();
        self.advance_remote_download();
    }

    fn advance_remote_download(&mut self) {
        while let Some((index, path, data_id)) = self.remote_download_queue.pop_front() {
            let Ok(file) = OpenOptions::new().write(true).create_new(true).open(&path) else {
                self.failed_remote_files += 1;
                continue;
            };
            self.active_remote_download = Some(RemoteDownload {
                stream_id: 0,
                index,
                data_id,
                path,
                file: Some(file),
                size: None,
                position: 0,
                completed: false,
                photo: None,
            });
            self.queue_remote_file_request(FileContentsFlags::SIZE, 0, 8);
            return;
        }
        let total = self.completed_remote_files + self.failed_remote_files;
        self.remote_download_result = Some(if total == 0 {
            "No safe remote files were available to download.".into()
        } else if self.failed_remote_files == 0 {
            format!("Downloaded {} remote file(s).", self.completed_remote_files)
        } else {
            format!(
                "Downloaded {} remote file(s); {} could not be saved.",
                self.completed_remote_files, self.failed_remote_files
            )
        });
    }

    fn queue_remote_file_request(&mut self, flags: FileContentsFlags, position: u64, size: u32) {
        let Some(active) = &mut self.active_remote_download else {
            return;
        };
        self.next_remote_stream_id = self.next_remote_stream_id.wrapping_add(1).max(1);
        active.stream_id = self.next_remote_stream_id;
        self.remote_file_requests.push_back(FileContentsRequest {
            stream_id: active.stream_id,
            index: active.index,
            flags,
            position,
            requested_size: size,
            data_id: active.data_id,
        });
    }

    fn handle_remote_file_response(&mut self, response: FileContentsResponse<'_>) {
        let receive_image = self.image_receive_enabled();
        let Some(active) = self.active_remote_download.as_mut() else {
            return;
        };
        if active.stream_id != response.stream_id() {
            return;
        }
        self.remote_file_deadline = None;
        if response.is_error() || (active.photo.is_some() && !receive_image) {
            self.fail_active_remote_download();
            return;
        }
        if active.size.is_none() {
            let Ok(size) = response.data_as_size() else {
                self.fail_active_remote_download();
                return;
            };
            let limit = if active.photo.is_some() {
                self.max_image_bytes as u64
            } else {
                MAX_REMOTE_FILE_SIZE
            };
            if size > limit || (size == 0 && active.photo.is_some()) {
                self.fail_active_remote_download();
                return;
            }
            active.size = Some(size);
            if size == 0 {
                active.completed = true;
                self.active_remote_download = None;
                self.completed_remote_files += 1;
                self.advance_remote_download();
            } else {
                let size = size.min(MAX_FILE_CHUNK as u64) as u32;
                self.queue_remote_file_request(FileContentsFlags::RANGE, 0, size);
            }
            return;
        }

        let size = active.size.unwrap_or_default();
        let remaining = size.saturating_sub(active.position);
        if response.data().is_empty()
            || response.data().len() > MAX_FILE_CHUNK
            || response.data().len() as u64 > remaining
        {
            self.fail_active_remote_download();
            return;
        }
        if let Some((_, bytes)) = &mut active.photo {
            bytes.extend_from_slice(response.data());
        } else if active.file.as_mut().is_none_or(|file| file.write_all(response.data()).is_err()) {
            self.fail_active_remote_download();
            return;
        }
        active.position += response.data().len() as u64;
        if active.position == size {
            if let Some((format, bytes)) = active.photo.as_ref() {
                self.received_image = decode_photo(bytes, *format, self.max_image_bytes).ok();
                self.active_remote_download = None;
                return;
            }
            active.completed = true;
            self.active_remote_download = None;
            self.completed_remote_files += 1;
            self.advance_remote_download();
        } else {
            let next = (size - active.position).min(MAX_FILE_CHUNK as u64) as u32;
            let position = active.position;
            self.queue_remote_file_request(FileContentsFlags::RANGE, position, next);
        }
    }

    fn fail_active_remote_download(&mut self) {
        if let Some(active) = self.active_remote_download.take() {
            if active.photo.is_some() {
                return;
            }
            drop(active);
            self.failed_remote_files += 1;
        }
        self.advance_remote_download();
    }

    fn image_receive_enabled(&self) -> bool {
        self.receive_enabled && self.image_gate.as_ref().is_none_or(|gate| {
            gate.load(std::sync::atomic::Ordering::Acquire)
        })
    }

    pub(super) fn cancel_request(&mut self) {
        self.pending = None;
    }

    pub(super) fn take_initial_format_list(&mut self) -> bool {
        std::mem::take(&mut self.initial_format_list_requested)
    }
}
