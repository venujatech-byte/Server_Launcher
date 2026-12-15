use super::clipboard_image::{decode_photo, photo_format, ClipboardImage, ImageSendEpoch, ImageSendGate};
use ironrdp::cliprdr::{backend::CliprdrBackend, pdu::*};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Copy, Default)]
pub(crate) struct ImageActivity {
    pub(crate) receiving: Option<Instant>,
    pub(crate) sending: Option<Instant>,
    pub(crate) sent: Option<Instant>,
}

include!("rdp_clipboard/state.rs");

impl ClipboardBackend {
    pub(super) fn take_reply(&mut self) -> Option<(OwnedFormatDataResponse, bool)> {
        let epoch = self.reply_image_epoch.take();
        let reply = self.reply.take()?;
        if epoch.is_some_and(|epoch| !self.image_send_gate.accepts(epoch)) {
            // The offer was stopped while this reply was being prepared.
            return Some((FormatDataResponse::new_error(), false));
        }
        Some((reply, epoch.is_some()))
    }

    pub(super) fn receiving_image(&self) -> bool {
        self.image_receive_enabled() && (!self.superseded && self.pending.is_some_and(|format| {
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

include!("rdp_clipboard/formats.rs");

include!("rdp_clipboard/tests.rs");

#[cfg(debug_assertions)]
pub(super) fn trace(event: std::fmt::Arguments<'_>) {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ENABLED.get_or_init(|| std::env::var("SL_RD_CLIPTRACE").as_deref() == Ok("1")) {
        eprintln!("[SL_RD] clipboard {event}");
    }
}
