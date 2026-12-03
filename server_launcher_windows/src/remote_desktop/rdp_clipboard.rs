use super::clipboard_image::{decode_photo, photo_format};
use ironrdp::cliprdr::{backend::CliprdrBackend, pdu::*};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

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
    pub(super) ready: bool,
    offered: VecDeque<ClipboardFormatId>,
    remote_png: Option<ClipboardFormatId>,
    pub(super) receive_enabled: bool,
    share_files_enabled: bool,
    max_image_bytes: usize,
    image_gate: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(super) local_text: Option<String>,
    pub(super) local_image: Option<super::clipboard_image::ClipboardImage>,
    pub(super) reply: Option<OwnedFormatDataResponse>,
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

    pub(super) fn with_image_gate(mut self, gate: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        self.image_gate = Some(gate);
        self
    }

    pub(super) fn set_local_text(&mut self, text: String) {
        self.local_files.clear();
        self.local_text = Some(text);
        self.local_image = None;
    }

    pub(super) fn set_local_image(&mut self, image: super::clipboard_image::ClipboardImage) {
        self.local_files.clear();
        self.local_text = None;
        self.local_image = Some(image);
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

    pub(super) fn receiving_image(&self) -> bool {
        self.image_receive_enabled() && (self.pending.is_some_and(|format| {
            Some(format) == self.remote_png
                || matches!(format, ClipboardFormatId::CF_DIB | ClipboardFormatId::CF_DIBV5)
        }) || self.active_remote_download.as_ref().is_some_and(|download| download.photo.is_some()))
    }

    pub(super) fn request_format(&mut self) -> Option<ClipboardFormatId> {
        if self.pending.is_some() {
            return None;
        }
        let format = self.offered.pop_front()?;
        self.pending = Some(format);
        self.superseded = false;
        Some(format)
    }
}

const PNG_FORMAT: ClipboardFormatId = ClipboardFormatId(0xc102);

pub(super) fn png_format() -> ClipboardFormat {
    ClipboardFormat { id: PNG_FORMAT, name: Some(ClipboardFormatName::new_static("PNG")) }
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
        self.reply = Some(match (&self.local_text, &self.local_image) {
            (_, Some(image)) if request.format == PNG_FORMAT => {
                super::vnc_clipboard::encode_png(image, self.max_image_bytes, self.max_image_bytes)
                    .map(FormatDataResponse::new_data).unwrap_or_else(|_| FormatDataResponse::new_error())
            }
            (Some(text), _) if request.format == ClipboardFormatId::CF_UNICODETEXT => {
                FormatDataResponse::new_unicode_string(text)
            }
            (_, Some(image)) if request.format == ClipboardFormatId::CF_DIBV5 => {
                super::clipboard_image::encode_dibv5_with_limit(image, self.max_image_bytes)
                    .map(FormatDataResponse::new_data).unwrap_or_else(|_| FormatDataResponse::new_error())
            }
            (_, Some(image)) if request.format == ClipboardFormatId::CF_DIB => {
                super::clipboard_image::encode_dib_with_limit(image, self.max_image_bytes)
                    .map(FormatDataResponse::new_data).unwrap_or_else(|_| FormatDataResponse::new_error())
            }
            _ => FormatDataResponse::new_error(),
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_photos_are_excluded_from_file_offers() {
        let mut backend = ClipboardBackend::new(true, true, 1024);
        backend.on_remote_file_list(&[
            FileDescriptor::new("photo.PNG"),
            FileDescriptor::new("picture.webp"),
            FileDescriptor::new("notes.txt"),
        ], None);
        assert_eq!(backend.remote_file_offer().1, 1);
        assert!(backend.take_remote_file_request().is_none());

        backend.on_remote_file_list(&[FileDescriptor::new("photo.JPG")], None);
        assert_eq!(backend.remote_file_offer().1, 0);
        assert!(backend.remote_download_progress().is_none());
        assert_eq!(backend.take_remote_file_request().unwrap().flags, FileContentsFlags::SIZE);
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
        backend.set_local_image(image.clone());
        backend.on_format_data_request(FormatDataRequest { format: PNG_FORMAT });
        let png = backend.reply.take().unwrap();
        assert!(!png.is_error());

        let mut remote = png_format();
        remote.id = ClipboardFormatId(0xc400);
        backend.on_remote_copy(&[remote]);
        assert_eq!(backend.request_format(), Some(ClipboardFormatId(0xc400)));
        backend.on_format_data_response(png);
        assert_eq!(backend.received_image, Some(image));
    }

    #[test]
    fn local_image_can_be_requested_in_both_dib_formats() {
        let image = super::super::clipboard_image::ClipboardImage {
            width: 1, height: 2, rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        let limit = super::super::clipboard_image::MAX_BYTES;
        let mut backend = ClipboardBackend::new(true, true, limit);
        backend.set_local_image(image.clone());

        for (format, header) in [(ClipboardFormatId::CF_DIBV5, 124), (ClipboardFormatId::CF_DIB, 40)] {
            backend.on_format_data_request(FormatDataRequest { format });
            let response = backend.reply.take().unwrap();
            assert!(!response.is_error());
            assert_eq!(u32::from_le_bytes(response.data()[..4].try_into().unwrap()), header);
            let decoded = super::super::clipboard_image::decode_dib_with_limit(response.data(), limit).unwrap();
            assert_eq!(decoded, image);
        }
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
        backend.set_local_image(image.clone());
        assert!(backend.local_files.is_empty());
        assert!(backend.local_text.is_none());
        assert_eq!(backend.local_image, Some(image));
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
