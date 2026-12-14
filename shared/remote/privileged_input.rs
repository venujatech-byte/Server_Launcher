/// Validate a password before writing a single sudo authentication line.
pub(crate) fn validate_password_line(value: &str) -> Result<(), &'static str> {
    if value.len() > 1023 || value.contains(['\r', '\n', '\0']) {
        return Err("Remote sudo requires a single-line password of at most 1023 bytes.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_bytes_and_line_delimiters() {
        assert!(validate_password_line(" synthetic ' password ").is_ok());
        assert!(validate_password_line(&"a".repeat(1023)).is_ok());
        assert!(validate_password_line(&"a".repeat(1024)).is_err());
        for invalid in ["new\nline", "return\r", "nul\0byte"] {
            assert!(validate_password_line(invalid).is_err());
        }
    }
}
