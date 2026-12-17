//! Only the Linux launcher-created PTY master has this EOF convention.
//! A plain pipe, an unrelated EIO or an unconfirmed hangup must stay errors.
use std::{
    fs::File,
    io::{self, Read},
    os::fd::AsRawFd,
};

pub(super) struct Master(pub(super) File);

impl Master {
    fn hung_up(&self) -> bool {
        let mut descriptor = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: 0,
            revents: 0,
        };
        // SAFETY: one writable pollfd for our live master and no blocking.
        let ready = unsafe { libc::poll(&mut descriptor, 1, 0) };
        ready == 1 && descriptor.revents == libc::POLLHUP
    }
}

impl Read for Master {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self.0.read(output) {
            Err(error) if error.raw_os_error() == Some(libc::EIO) && self.hung_up() => Ok(0),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, os::fd::FromRawFd, ptr};

    #[test]
    fn master_preserves_tail_then_reports_only_the_real_slave_hangup_as_eof() {
        let (mut master, mut slave) = (-1, -1);
        // SAFETY: valid output slots and no optional terminal parameters.
        let rc = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
            )
        };
        assert_eq!(rc, 0, "{}", io::Error::last_os_error());
        // SAFETY: successful openpty returned two fresh, independently owned fds.
        let (mut master, mut slave) =
            unsafe { (Master(File::from_raw_fd(master)), File::from_raw_fd(slave)) };
        assert!(!master.hung_up());
        slave.write_all(b"tail").unwrap();
        drop(slave);
        let mut output = Vec::new();
        master.read_to_end(&mut output).unwrap();
        assert_eq!(output, b"tail");
        assert!(master.hung_up());
    }
}
