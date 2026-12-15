use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Signals {
    pub rdp_receiving: Option<Instant>,
    pub rdp_sending: Option<Instant>,
    pub rdp_sent: Option<Instant>,
    pub ssh_sending: bool,
    pub ssh_received_bytes: Option<u64>,
    pub writing_image: Option<Instant>,
    pub ssh_sent: Option<Instant>,
    pub copied_to_local_clipboard: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Popup {
    Sending,
    Receiving { bytes: u64 },
    Writing,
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
            if event < since {
                return None;
            }
            Duration::from_secs(seconds)
                .checked_sub(now.checked_duration_since(event)?)
                .filter(|time| !time.is_zero())
        };
        if send && (self.ssh_sending || self.rdp_sending.and_then(|at| remaining(at, 60)).is_some())
        {
            return Some((Popup::Sending, None));
        }
        if receive
            && (self.ssh_received_bytes.is_some()
                || self
                    .rdp_receiving
                    .and_then(|at| remaining(at, 30))
                    .is_some())
        {
            return Some((
                Popup::Receiving {
                    bytes: self.ssh_received_bytes.unwrap_or_default(),
                },
                None,
            ));
        }
        if receive && self.writing_image.is_some_and(|offered| offered >= since) {
            return Some((Popup::Writing, None));
        }
        [
            (
                send,
                self.rdp_sent.max(self.ssh_sent),
                "Image sent to remote",
            ),
            (
                receive,
                self.copied_to_local_clipboard,
                "Image copied to this PC",
            ),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_and_expiry_are_independent() {
        let now = Instant::now();
        let since = now - Duration::from_secs(90);
        let signals = || Signals {
            ssh_sending: true,
            ssh_received_bytes: Some(4096),
            ..Signals::default()
        };
        assert_eq!(
            signals().visible(now, since, true, false),
            Some((Popup::Sending, None))
        );
        assert_eq!(
            signals().visible(now, since, false, true),
            Some((Popup::Receiving { bytes: 4096 }, None))
        );
        assert_eq!(signals().visible(now, since, false, false), None);
        assert_eq!(
            Signals {
                rdp_receiving: Some(now - Duration::from_secs(30)),
                ..Signals::default()
            }
            .visible(now, since, true, true),
            None
        );
    }

    #[test]
    fn completion_uses_actual_fresh_transfer_and_not_a_previous_session() {
        let now = Instant::now();
        let since = now - Duration::from_secs(2);
        let signals = || Signals {
            rdp_sent: Some(now - Duration::from_millis(300)),
            ssh_sent: Some(now - Duration::from_secs(3)),
            copied_to_local_clipboard: Some(now - Duration::from_millis(500)),
            ..Signals::default()
        };
        assert_eq!(
            signals().visible(now, since, true, true),
            Some((
                Popup::Complete("Image sent to remote"),
                Some(Duration::from_millis(2700))
            ))
        );
        assert_eq!(
            signals().visible(now, since, false, true),
            Some((
                Popup::Complete("Image copied to this PC"),
                Some(Duration::from_millis(2500))
            ))
        );
        assert!(signals().visible(now, now, true, true).is_none());
    }
}
