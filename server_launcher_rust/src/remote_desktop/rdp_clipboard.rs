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

include!("../../../shared/remote_desktop/rdp_clipboard/state.rs");

impl ClipboardBackend {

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

include!("../../../shared/remote_desktop/rdp_clipboard/formats.rs");

include!("../../../shared/remote_desktop/rdp_clipboard/tests.rs");
