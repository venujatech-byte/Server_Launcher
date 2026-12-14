use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Signals {
    pub rdp_receiving: Option<Instant>,
    pub rdp_sending: Option<Instant>,
    pub rdp_sent: Option<Instant>,
    pub ssh_sending: bool,
    pub ssh_received_bytes: u64,
    pub ssh_sent: Option<Instant>,
    pub copied_to_local_clipboard: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Popup {
    Sending,
    Receiving { bytes: u64 },
    Complete(&'static str),
}

impl Signals {
    pub(super) fn visible(
        self,
        now: Instant,
        since: Instant,
        send: bool,
        receive: bool,
    ) -> Option<(Popup, Option<Duration>)> {
        let remaining = |event: Instant, seconds| {
            if event < since { return None; }
            Duration::from_secs(seconds)
                .checked_sub(now.checked_duration_since(event)?)
                .filter(|time| !time.is_zero())
        };
        if send && (self.ssh_sending || self.rdp_sending.and_then(|at| remaining(at, 60)).is_some()) {
            return Some((Popup::Sending, None));
        }
        if receive && (self.ssh_received_bytes > 0
            || self.rdp_receiving.and_then(|at| remaining(at, 30)).is_some())
        {
            return Some((Popup::Receiving { bytes: self.ssh_received_bytes }, None));
        }
        [
            (send, self.rdp_sent.max(self.ssh_sent), "Image sent to remote"),
            (receive, self.copied_to_local_clipboard, "Image copied to this PC"),
        ]
        .into_iter()
        .filter_map(|(enabled, at, label)| {
            let at = at.filter(|_| enabled)?;
            Some((remaining(at, 3)?, label))
        })
        .max_by_key(|(remaining, _)| *remaining)
        .map(|(remaining, label)| (Popup::Complete(label), Some(remaining)))
    }
}
