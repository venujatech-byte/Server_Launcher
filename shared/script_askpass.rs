// Keep the password as data and expose only the askpass program's path to sudo.
use std::path::PathBuf;

pub(super) fn setup(password: Option<&str>) -> Option<(PathBuf, PathBuf)> {
    let password = password.filter(|value| !value.is_empty())?;
    #[cfg(unix)]
    {
        let (dir, askpass) = prepare(password).ok()?;
        Some((dir.keep(), askpass))
    }
    #[cfg(not(unix))]
    {
        let _ = password;
        None
    }
}

#[cfg(unix)]
fn prepare(password: &str) -> std::io::Result<(tempfile::TempDir, PathBuf)> {
    use std::{fs::{OpenOptions, Permissions}, io::Write, os::unix::fs::{OpenOptionsExt, PermissionsExt}};
    let dir = tempfile::Builder::new()
        .prefix(".sl_askpass_")
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let path = dir.path();
    let mut data = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path.join("password"))?;
    data.write_all(password.as_bytes())?;
    data.write_all(b"\n")?;

    let mut askpass = OpenOptions::new().write(true).create_new(true).mode(0o700).open(path.join("askpass"))?;
    askpass.write_all(b"#!/bin/sh\nexec cat \"${0%/*}/password\"\n")?;
    let sudo = super::which_sudo().unwrap_or_else(|| "/usr/bin/sudo".to_owned());
    let mut wrapper = OpenOptions::new().write(true).create_new(true).mode(0o700).open(path.join("sudo"))?;
    writeln!(wrapper, "#!/bin/sh\nexport SUDO_ASKPASS=\"${{0%/*}}/askpass\"\nexec \"{sudo}\" -A \"$@\"")?;
    let askpass = path.join("askpass");
    Ok((dir, askpass))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn local_askpass_keeps_test_credentials_in_owner_only_data() {
        let synthetic = "dummy test-only ' credential";
        let (dir, program) = prepare(synthetic).unwrap();
        let data = dir.path().join("password");
        assert_eq!(fs::read_to_string(&data).unwrap(), format!("{synthetic}\n"));
        assert!(!fs::read_to_string(program).unwrap().contains(synthetic));
        assert!(!fs::read_to_string(dir.path().join("sudo")).unwrap().contains(synthetic));
        assert_eq!(fs::metadata(data).unwrap().permissions().mode() & 0o077, 0);
        assert_eq!(fs::metadata(dir.path()).unwrap().permissions().mode() & 0o077, 0);
    }
}
