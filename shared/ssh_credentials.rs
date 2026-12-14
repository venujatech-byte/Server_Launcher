use crate::config::{ConfigFile, SshRemoteHost};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::io::Write;

// Allowlist policy flags so nested diagnostics never include credential fields.
impl std::fmt::Debug for crate::config::SshRemoteHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshRemoteHost")
            .field("strict_host_key", &self.strict_host_key)
            .field("use_agent", &self.use_agent)
            .finish_non_exhaustive()
    }
}

pub(crate) fn binding(host: &crate::config::SshRemoteHost) -> String {
    let mut digest = Sha256::new();
    for part in [&host.id, &host.host, &host.user] {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part.as_bytes());
    }
    digest.update(host.port.to_le_bytes());
    format!("{:x}", digest.finalize())
}
use std::process::Command;
#[cfg(not(windows))]
use std::process::Stdio;

pub(crate) fn ssh_policy_args(host: &SshRemoteHost) -> Vec<&'static str> {
    let host_key = if host.strict_host_key {
        "StrictHostKeyChecking=yes"
    } else {
        "StrictHostKeyChecking=accept-new"
    };
    let mut args = vec!["-o", host_key];
    if !host.use_agent {
        args.extend(["-o", "IdentityAgent=none"]);
    }
    args
}

pub(crate) fn configure_saved_ssh_askpass(command: &mut Command, host: &SshRemoteHost) -> bool {
    host.credential_ref.is_some()
        && configure_ssh_askpass_at(command, host, &ConfigFile::default_path()).is_ok()
}

pub(crate) fn configure_ssh_askpass_at(
    command: &mut Command,
    host: &SshRemoteHost,
    config: &std::path::Path,
) -> std::io::Result<()> {
    let executable = std::env::current_exe()?;
    command
        .args(["-o", "NumberOfPasswordPrompts=1"])
        .env("SSH_ASKPASS", executable)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("DISPLAY", "server-launcher-askpass")
        .env("SERVER_LAUNCHER_ASKPASS_CONFIG", config)
        .env("SERVER_LAUNCHER_ASKPASS_HOST", &host.id)
        .env("SERVER_LAUNCHER_ASKPASS_BINDING", binding(host));
    Ok(())
}

pub(crate) fn write_ssh_askpass_secret(entered: Option<String>) -> Result<(), String> {
    use std::path::PathBuf;
    use zeroize::Zeroizing;

    let password = if let Some(password) = entered {
        let prompt = std::env::args().nth(1).unwrap_or_default();
        if !prompt.trim().to_ascii_lowercase().ends_with("password:") {
            return Err("OpenSSH requested a credential other than the entered password.".into());
        }
        Zeroizing::new(password)
    } else {
        let path = std::env::var_os("SERVER_LAUNCHER_ASKPASS_CONFIG")
            .map(PathBuf::from)
            .ok_or_else(|| "Credential helper configuration is missing.".to_owned())?;
        let id = std::env::var("SERVER_LAUNCHER_ASKPASS_HOST")
            .map_err(|_| "Credential helper host is missing.")?;
        let mut config = ConfigFile::load_from_file(&path);
        let host = config
            .ssh_hosts
            .iter_mut()
            .find(|host| host.id == id)
            .ok_or_else(|| "Saved SSH host was not found.".to_owned())?;
        let binding = binding(host);
        if let Ok(expected) = std::env::var("SERVER_LAUNCHER_ASKPASS_BINDING") {
            if expected != binding {
                return Err("The saved SSH host has changed.".into());
            }
            let prompt = std::env::args().nth(1).unwrap_or_default();
            if !prompt.trim().to_ascii_lowercase().ends_with("password:") {
                return Err("OpenSSH requested a credential other than the saved password.".into());
            }
        }
        if let Some(reference) = host.credential_ref.as_deref() {
            Zeroizing::new(load(reference, &binding)?)
        } else {
            Zeroizing::new(std::mem::take(&mut host.password))
        }
    };
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err("Saved SSH password is unavailable or invalid for askpass.".into());
    }
    let mut output = std::io::stdout().lock();
    output
        .write_all(password.as_bytes())
        .and_then(|()| output.write_all(b"\n"))
        .and_then(|()| output.flush())
        .map_err(|_| "Could not return the saved SSH password to OpenSSH.".to_owned())
}

#[cfg(not(windows))]
fn run(mut command: Command, input: Option<&str>) -> Result<String, String> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("Credential store unavailable: {error}"))?;
    let written = if let Some(data) = input {
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(data.as_bytes())
    } else {
        Ok(())
    };
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err("The system credential store could not complete the request.".into());
    }
    written.map_err(|error| error.to_string())?;
    String::from_utf8(output.stdout)
        .map(|text| text.trim().to_owned())
        .map_err(|_| "Invalid credential-store response.".into())
}

#[cfg(not(windows))]
const SERVICE: &str = "org.server_launcher.ssh";

#[cfg(not(windows))]
pub(crate) fn protect(password: &str, binding: &str) -> Result<String, String> {
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| "Could not generate a credential identifier.")?;
    let key = STANDARD.encode(nonce);
    let mut command = Command::new("secret-tool");
    command.args([
        "store",
        "--label=Server Launcher SSH",
        "application",
        SERVICE,
        "credential",
        &key,
        "target",
        binding,
    ]);
    run(command, Some(&STANDARD.encode(password)))?;
    Ok(key)
}

#[cfg(not(windows))]
pub(crate) fn load(reference: &str, binding: &str) -> Result<String, String> {
    let mut command = Command::new("secret-tool");
    command.args([
        "lookup",
        "application",
        SERVICE,
        "credential",
        reference,
        "target",
        binding,
    ]);
    decode(&run(command, None)?)
}

#[cfg(windows)]
fn dpapi(input: &[u8], binding: &str, protect: bool) -> Result<String, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    use zeroize::Zeroize;

    fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, String> {
        Ok(CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into().map_err(|_| "Credential is too large.")?,
            pbData: bytes.as_ptr().cast_mut(),
        })
    }
    let input = blob(input)?;
    // Preserve .NET ProtectedData's CurrentUser scope and exact UTF-8 entropy.
    let entropy = blob(binding.as_bytes())?;
    let flags = CRYPTPROTECT_UI_FORBIDDEN;
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI reads both borrowed input buffers during this call only.
    // The successful output belongs to us until LocalFree, including on bad UTF-8.
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, null(), &entropy, null(), null(), flags, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), &entropy, null(), null(), flags, &mut out)
        };
        if ok == 0 || out.pbData.is_null() {
            return Err("Could not access this Windows credential.".into());
        }
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = if protect {
            Ok(STANDARD.encode(&*bytes))
        } else {
            std::str::from_utf8(bytes).map(str::to_owned).map_err(|_| "Invalid protected credential.".into())
        };
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        result
    }
}

#[cfg(windows)]
pub(crate) fn protect(password: &str, binding: &str) -> Result<String, String> {
    dpapi(password.as_bytes(), binding, true)
}

#[cfg(windows)]
pub(crate) fn load(reference: &str, binding: &str) -> Result<String, String> {
    let blob = STANDARD.decode(reference).map_err(|_| "Invalid protected credential.")?;
    dpapi(&blob, binding, false)
}

#[cfg(not(windows))]
fn decode(value: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(value)
        .map_err(|_| "Invalid protected credential.")?;
    String::from_utf8(bytes).map_err(|_| "Invalid protected credential.".into())
}

pub(crate) fn discard(references: Vec<String>) {
    #[cfg(not(windows))]
    if !references.is_empty() {
        std::thread::spawn(move || {
            for reference in references {
                let mut command = Command::new("secret-tool");
                command.args(["clear", "application", SERVICE, "credential", &reference]);
                if let Err(error) = run(command, None) {
                    eprintln!("Could not remove an unused SSH credential: {error}");
                }
            }
        });
    }
    #[cfg(windows)]
    drop(references); // DPAPI stores the protected bytes in the config itself.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn dpapi_preserves_utf8_and_rejects_another_binding() {
        let sample = "sample 😀 key";
        let blob = protect(sample, "test-a").unwrap();
        assert!(load(&blob, "test-a").is_ok_and(|value| value == sample));
        assert!(load(&blob, "test-b").is_err());
    }

    #[test]
    fn askpass_binds_the_selected_profile_and_custom_config() {
        let host: SshRemoteHost = serde_json::from_str(
            r#"{"id":"test","name":"Test","host":"example.invalid"}"#,
        ).unwrap();
        let config = std::path::Path::new("custom config.json");
        let mut command = Command::new("ssh");
        configure_ssh_askpass_at(&mut command, &host, config).unwrap();
        let env = |name: &str| command.get_envs().find(|(key, _)| *key == name).unwrap().1.unwrap();
        assert_eq!(env("SERVER_LAUNCHER_ASKPASS_CONFIG"), config.as_os_str());
        assert_eq!(env("SERVER_LAUNCHER_ASKPASS_HOST"), host.id.as_str());
        assert_eq!(env("SERVER_LAUNCHER_ASKPASS_BINDING"), binding(&host).as_str());
    }

    #[test]
    fn legacy_password_is_read_but_never_serialized() {
        let mut host: crate::config::SshRemoteHost = serde_json::from_str(
            r#"{"id":"example","name":"Test","host":"example.invalid","password":"dummy-password"}"#,
        ).unwrap();
        assert_eq!(host.password, "dummy-password");
        host.credential_ref = Some("dummy-reference".into());
        assert!(!format!("{host:?}").contains("dummy-"));
        assert!(serde_json::to_value(&host)
            .unwrap()
            .get("password")
            .is_none());
        let original = binding(&host);
        host.port += 1;
        assert_ne!(original, binding(&host));
    }
}
