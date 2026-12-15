//! Preserve local Scripts line display while reporting an actual stream EOF.

use std::io::{BufRead, BufReader, Read};

pub(super) fn read_lines(input: impl Read, mut display: impl FnMut(&str)) -> bool {
    let mut reader = BufReader::new(input);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return true,
            Err(_) => return false,
            Ok(_) => {
                if line.last() == Some(&b'\n') {
                    line.pop();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                }
                // Invalid text was never displayed. It is not an I/O failure.
                if let Ok(text) = std::str::from_utf8(&line) {
                    display(text);
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn keeps_line_and_invalid_encoding_behavior_but_requires_eof() {
    let mut lines = Vec::new();
    assert!(read_lines(&b"one\r\n\n\xff\nlast\r"[..], |line| lines
        .push(line.to_owned())));
    assert_eq!(lines, ["one", "", "last\r"]);

    struct FailedRead;
    impl Read for FailedRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("synthetic script read failure"))
        }
    }
    assert!(!read_lines(FailedRead, |_| panic!(
        "failed read produced display text"
    )));
}
