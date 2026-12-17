use crate::config::{ConfigFile, SshRemoteHost};
pub(crate) use launcher_core::credential_store::{discard, load, protect};
use sha2::{Digest, Sha256};
use std::{ffi::OsStr, io::Write, path::{Path, PathBuf}};
use zeroize::Zeroizing;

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

fn is_password_prompt(prompt: &str) -> bool {
    prompt.trim().to_ascii_lowercase().ends_with("password:")
}

fn saved_askpass_password(
    path: &Path,
    id: &str,
    expected: Option<&str>,
    prompt: &str,
    hint: Option<&OsStr>,
    read: impl FnOnce(&Path) -> Result<ConfigFile, String>,
    fetch: impl FnOnce(&str, &str) -> Result<String, String>,
) -> Result<Zeroizing<String>, String> {
    if !is_password_prompt(prompt)
        || matches!(hint.and_then(OsStr::to_str), Some("confirm" | "none"))
    {
        return Err("OpenSSH requested a credential other than the saved password.".into());
    }
    let expected = expected.filter(|value| {
        value.len() == 64 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }).ok_or("The saved SSH host binding is missing or invalid.")?;

    let mut config = read(path).map_err(|_| "Saved SSH helper settings are unavailable.")?;
    let host = config.ssh_hosts.iter_mut().find(|host| host.id == id)
        .ok_or("Saved SSH host was not found.")?;
    let selected = binding(host);
    if expected != selected {
        return Err("The saved SSH host has changed.".into());
    }
    match host.credential_ref.as_deref() {
        Some(reference) => fetch(reference, &selected).map(Zeroizing::new),
        None => Ok(Zeroizing::new(std::mem::take(&mut host.password))),
    }
}

pub(crate) fn write_ssh_askpass_secret(entered: Option<String>) -> Result<(), String> {
    let prompt = std::env::args_os().nth(1);
    let prompt = prompt.as_deref().and_then(OsStr::to_str).unwrap_or_default();
    let password = if let Some(password) = entered {
        let password = Zeroizing::new(password);
        if !is_password_prompt(prompt) {
            return Err("OpenSSH requested a credential other than the entered password.".into());
        }
        password
    } else {
        let path = std::env::var_os("SERVER_LAUNCHER_ASKPASS_CONFIG").map(PathBuf::from)
            .ok_or("Credential helper configuration is missing.")?;
        let id = std::env::var("SERVER_LAUNCHER_ASKPASS_HOST")
            .map_err(|_| "Credential helper host is missing.")?;
        let expected = std::env::var("SERVER_LAUNCHER_ASKPASS_BINDING").ok();
        let hint = std::env::var_os("SSH_ASKPASS_PROMPT");
        saved_askpass_password(&path, &id, expected.as_deref(), prompt, hint.as_deref(),
            ConfigFile::try_load_from_file, load)?
    };
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err("Saved SSH password is unavailable or invalid for askpass.".into());
    }
    let mut output = std::io::stdout().lock();
    output.write_all(password.as_bytes())
        .and_then(|()| output.write_all(b"\n"))
        .and_then(|()| output.flush())
        .map_err(|_| "Could not return the saved SSH password to OpenSSH.".to_owned())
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

    fn synthetic_config() -> ConfigFile {
        let mut config = ConfigFile::default();
        config.ssh_hosts.push(serde_json::from_str(
            r#"{"id":"fixture","name":"Fixture","host":"ssh.example.invalid","password":"legacy fixture"}"#,
        ).unwrap());
        config
    }

    #[test]
    fn askpass_rejects_other_prompts_before_settings_or_provider_access() {
        let valid = "b".repeat(64);
        for (prompt, hint) in [
            ("", None), ("Enter passphrase for key:", None), ("Continue connecting?", None),
            ("Host password:", Some("confirm")), ("Host password:", Some("none")),
        ] {
            assert!(saved_askpass_password(
                Path::new("fixture"), "fixture", Some(&valid), prompt, hint.map(OsStr::new),
                |_| panic!("denied prompt must not read settings"),
                |_, _| panic!("denied prompt must not access a provider"),
            ).is_err());
        }
    }

    #[test]
    fn askpass_requires_a_canonical_binding_before_settings_access() {
        for invalid in [String::new(), "A".repeat(64), "a".repeat(63), "g".repeat(64)] {
            assert!(saved_askpass_password(
                Path::new("fixture"), "fixture", Some(&invalid), "Host password:", None,
                |_| panic!("invalid binding must not read settings"),
                |_, _| panic!("invalid binding must not access a provider"),
            ).is_err());
        }
        assert!(saved_askpass_password(
            Path::new("fixture"), "fixture", None, "Host password:", None,
            |_| panic!("missing binding must not read settings"),
            |_, _| panic!("missing binding must not access a provider"),
        ).is_err());
    }

    #[test]
    fn askpass_rejects_changed_and_missing_host_before_provider_access() {
        let expected = binding(&synthetic_config().ssh_hosts[0]);
        for id in ["fixture", "missing"] {
            let mut config = synthetic_config();
            config.ssh_hosts[0].port += 1;
            config.ssh_hosts[0].credential_ref = Some("fixture reference".into());
            assert!(saved_askpass_password(
                Path::new("fixture"), id, Some(&expected), "Host password:", None,
                |_| Ok(config), |_, _| panic!("wrong host must not access a provider"),
            ).is_err());
        }
    }

    #[test]
    fn askpass_loads_only_the_bound_reference_or_legacy_inline_value() {
        let mut config = synthetic_config();
        let expected = binding(&config.ssh_hosts[0]);
        config.ssh_hosts[0].credential_ref = Some("fixture reference".into());
        let credential = saved_askpass_password(
            Path::new("fixture"), "fixture", Some(&expected), "Host Password: ", None,
            |_| Ok(config), |reference, checked_binding| {
                assert_eq!(reference, "fixture reference");
                assert_eq!(checked_binding, expected);
                Ok("provider fixture".into())
            },
        ).unwrap();
        assert_eq!(credential.as_str(), "provider fixture");
        let credential = saved_askpass_password(
            Path::new("fixture"), "fixture", Some(&expected), "Host password:", None,
            |_| Ok(synthetic_config()), |_, _| panic!("inline fixture must not access a provider"),
        ).unwrap();
        assert_eq!(credential.as_str(), "legacy fixture");
    }

}
