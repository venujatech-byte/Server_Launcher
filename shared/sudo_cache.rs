use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Only an explicit authentication prompt can populate this cache.
/// Refreshing panels or reusing a password does not extend its lifetime.
#[derive(Default)]
pub(crate) struct SudoCache(Option<(Instant, Zeroizing<String>)>);

impl SudoCache {
    const TTL: Duration = Duration::from_secs(5 * 60);

    pub(crate) fn remember(&mut self, password: &str) {
        self.0 = Some((Instant::now() + Self::TTL, Zeroizing::new(password.to_owned())));
    }

    fn live(&self) -> Option<&Zeroizing<String>> {
        let (expires, password) = self.0.as_ref()?;
        (Instant::now() < *expires).then_some(password)
    }

    pub(crate) fn copy(&self) -> Option<Zeroizing<String>> {
        self.live().cloned()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live().is_none()
    }

    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    pub(crate) fn expire(&mut self) {
        if self.is_empty() {
            self.clear();
        }
    }
}

#[cfg(test)]
#[test]
fn expired_sudo_password_cannot_be_read_or_refreshed() {
    let mut password = SudoCache::default();
    password.remember("synthetic passphrase");
    assert_eq!(password.copy().unwrap().as_str(), "synthetic passphrase");
    password.0.as_mut().unwrap().0 = Instant::now();
    assert!(password.copy().is_none());
    password.expire();
    assert!(password.0.is_none());
}
