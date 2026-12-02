use std::{
    io::{self, Read},
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};

const BANNER: &str = "Tailscale SSH requires an additional check.";
const PROMPT: &str = "To authenticate, visit:";
const PREFIX: &str = "https://login.tailscale.com/a/";

fn check_url(line: &str) -> Option<&str> {
    let url = line.strip_prefix(PROMPT)?.trim();
    let token = url.strip_prefix(PREFIX)?;
    (!token.is_empty()
        && token.len() <= 128
        && token.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')))
        .then_some(url)
}

pub(super) struct TailscaleCheck<R> {
    reader: R,
    line: Vec<u8>,
    banner_seen: bool,
    offered: bool,
}

impl<R> TailscaleCheck<R> {
    pub(super) fn new(reader: R) -> Self {
        Self { reader, line: Vec::new(), banner_seen: false, offered: false }
    }

    pub(super) fn offered(&self) -> bool {
        self.offered
    }

    fn consume(&mut self, bytes: &[u8]) -> Option<String> {
        if self.offered {
            return None;
        }
        for &byte in bytes {
            if byte == b'\n' {
                let line = std::str::from_utf8(&self.line).unwrap_or_default().trim();
                let line = line.strip_prefix('#').unwrap_or(line).trim();
                if self.banner_seen {
                    if let Some(url) = check_url(line) {
                        self.offered = true;
                        return Some(url.to_owned());
                    }
                }
                if !line.is_empty() {
                    self.banner_seen = line == BANNER;
                }
                self.line.clear();
            } else if self.line.len() <= 512 {
                self.line.push(byte);
            }
        }
        None
    }
}

impl<R: Read> Read for TailscaleCheck<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(buffer)?;
        if let Some(url) = self.consume(&buffer[..count]) {
            open_once(&url);
        }
        Ok(count)
    }
}

fn open_once(url: &str) {
    static LAST_OPENED: Mutex<Option<(String, Instant)>> = Mutex::new(None);
    let Ok(mut last) = LAST_OPENED.lock() else { return };
    if last.as_ref().is_some_and(|(previous, at)| {
        previous == url && at.elapsed() < Duration::from_secs(120)
    }) {
        return;
    }
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Ok(mut child) = Command::new(program).arg(url).spawn() {
        *last = Some((url.to_owned(), Instant::now()));
        std::thread::spawn(move || { let _ = child.wait(); });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accepts_the_tailscale_check_url() {
        assert_eq!(
            check_url("To authenticate, visit: https://login.tailscale.com/a/test123"),
            Some("https://login.tailscale.com/a/test123"),
        );
        for url in [
            "http://login.tailscale.com/a/test123",
            "https://login.tailscale.com.example/a/test123",
            "https://login.tailscale.com/a/test123?redirect=example",
            "https://login.tailscale.com/a/",
            "https://login.tailscale.com/start",
        ] {
            assert_eq!(check_url(&format!("{PROMPT} {url}")), None);
        }
    }

    #[test]
    fn waits_for_a_complete_prompt_and_only_offers_it_once() {
        let mut check = TailscaleCheck::new(io::empty());
        let banner = b"# Tailscale SSH requires an additional check.\r\n";
        let prompt = b"# To authenticate, visit: https://login.tailscale.com/a/test123\r\n";
        assert_eq!(check.consume(prompt), None);
        assert_eq!(check.consume(banner), None);
        assert_eq!(check.consume(&prompt[..prompt.len() - 2]), None);
        assert_eq!(
            check.consume(b"\r\n").as_deref(),
            Some("https://login.tailscale.com/a/test123"),
        );
        assert_eq!(check.consume(banner), None);
        assert_eq!(check.consume(prompt), None);
    }
}
