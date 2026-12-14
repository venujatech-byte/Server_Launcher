//! Read project metadata from the chosen SSH folder without executing project code.

use super::*;
use crate::remote::shell_quote;

const RECORD: &str = r#"umask 077
scratch=$(mktemp "${TMPDIR:-/tmp}/server-launcher-detect.XXXXXXXX") || exit 1
trap 'rm -f -- "$scratch"' 0
trap 'exit 125' HUP INT TERM
record() {
    if [ -L "$1" ] || { [ -e "$1" ] && [ ! -f "$1" ]; }; then exit 1; fi
    if [ ! -f "$1" ]; then return; fi
    printf '%s ' "$1"
    if [ "$2" -gt 0 ]; then
        [ "$(stat -c '%s' -- "$1")" -le "$2" ] || exit 1
        before=$(stat -c '%d:%i:%s:%y:%z' -- "$1") || exit 1
        dd if="$1" of="$scratch" iflag=nofollow,nonblock,count_bytes count="$(($2 + 1))" status=none || exit 1
        [ "$(wc -c < "$scratch")" -le "$2" ] || exit 1
        [ "$(stat -c '%d:%i:%s:%y:%z' -- "$1")" = "$before" ] || exit 1
        base64 -w 0 "$scratch" || exit 1
    fi
    printf '\n'
}
"#;

pub(in crate::docker) fn detect_remote(
    host: &crate::config::SshRemoteHost,
    directory: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(String, Facts), String> {
    use base64::Engine as _;

    let mut script = project_script(&host.remote_cwd, directory)?;
    script.push_str(RECORD);
    // Leave room for the working directory, then budget for each encoded record.
    let mut max_output = 16 * 1024;
    let mut requested = Vec::new();
    for (file, limit) in std::iter::once(("package.json", CONFIG_LIMIT))
        .chain(manifests::TEXT.iter().map(|&file| (file, CONFIG_LIMIT)))
        .chain(manifests::LOCKFILES.iter().map(|&file| (file, LOCK_LIMIT)))
        .chain(manifests::MARKERS.iter().map(|&file| (file, 0)))
        .chain(VITE_CONFIG.iter().copied().map(|file| (file, CONFIG_LIMIT)))
        .chain(LOCKS.iter().map(|&(file, manager)| {
            (
                file,
                if manager == PackageManager::Npm {
                    LOCK_LIMIT
                } else {
                    0
                },
            )
        }))
        .chain(
            [
                "Dockerfile",
                ".dockerignore",
                "Dockerfile.dockerignore",
            ]
            .into_iter()
            .map(|file| (file, 0)),
        )
    {
        use std::fmt::Write as _;
        requested.push(file);
        writeln!(script, "record {} {limit}", shell_quote(file)).unwrap();
        max_output += file.len() as u64 + 2 + (limit + 1).div_ceil(3) * 4;
    }
    let output = crate::docker::transport::capture::project_output(host, &script, cancel, max_output)
        .map_err(|error| format!("Could not inspect the SSH project: {error}"))?;
    if !output.status.success() {
        return Err("Could not read project metadata on the selected SSH host. Check the folder, permissions and SSH connection.".into());
    }
    let text = std::str::from_utf8(&output.stdout).map_err(|_| "Invalid SSH metadata response.")?;
    let (directory, text) = text
        .split_once('\n')
        .filter(|(path, _)| path.starts_with('/') && !path.chars().any(char::is_control))
        .ok_or("The SSH host did not return an absolute project folder.")?;
    let entries = metadata_records(text, &requested)?;
    let facts = detect(
        |name| Ok(entries.contains_key(name)),
        |name, limit| {
            entries
                .get(name)
                .map(|data| {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|_| "Invalid SSH metadata response.".to_owned())?;
                    if bytes.len() as u64 > limit {
                        return Err(format!("{name} exceeds the detection size limit."));
                    }
                    String::from_utf8(bytes).map_err(|_| format!("{name} must be UTF-8."))
                })
                .transpose()
        },
    )?;
    Ok((directory.into(), facts))
}

fn project_script(cwd: &str, directory: &str) -> Result<String, String> {
    let trimmed = directory.trim_end_matches('/');
    let directory = if trimmed.is_empty() && directory.starts_with('/') {
        "/"
    } else {
        trimmed
    };
    if directory.chars().any(char::is_control) {
        return Err("Enter a valid project folder on the source machine.".into());
    }
    let mut script = String::from("set -eu\nunset CDPATH\n");
    let project = match directory {
        "~" => "\"$HOME\"".into(),
        path if path.starts_with("~/") => format!("\"$HOME\"/{}", shell_quote(&path[2..])),
        path if path.starts_with('/') => shell_quote(path),
        path => {
            let cwd = cwd.trim();
            if !cwd.is_empty() {
                let base = if cwd == "-" { "./-" } else { cwd };
                script.push_str(&format!("cd -- {} || exit 1\n", shell_quote(base)));
            }
            shell_quote(&format!("./{path}"))
        }
    };
    script.push_str(&format!(
        "project={project}\n[ ! -L \"$project\" ] && cd -P \"$project\" || exit 1\npwd -P\n",
    ));
    Ok(script)
}

#[test]
fn relative_projects_require_the_saved_base_folder() {
    let relative = project_script("/missing folder", "project").unwrap();
    assert!(relative.contains("cd -- '/missing folder' || exit 1"));
    assert!(relative.contains("unset CDPATH"));
    assert!(relative.contains("project='./project'"));
    for path in ["/absolute", "~/project", "~"] {
        assert!(!project_script("/missing folder", path).unwrap().contains("missing folder"));
    }
}

fn metadata_records<'a>(
    text: &'a str, requested: &[&str],
) -> Result<std::collections::HashMap<&'a str, &'a str>, &'static str> {
    let mut entries = std::collections::HashMap::new();
    for line in text.lines() {
        let (name, data) = line.split_once(' ').ok_or("Invalid SSH metadata response.")?;
        if !requested.contains(&name) || entries.insert(name, data).is_some() {
            return Err("Unexpected or duplicate SSH project metadata.");
        }
    }
    Ok(entries)
}

#[test]
fn metadata_accepts_only_unique_requested_files() {
    let names = ["package.json", "Dockerfile"];
    assert_eq!(metadata_records("Dockerfile \n", &names).unwrap()["Dockerfile"], "");
    for text in ["package.json", "unknown ", "Dockerfile \nDockerfile "] {
        assert!(metadata_records(text, &names).is_err());
    }
}

#[cfg(unix)]
#[test]
fn failed_metadata_read_is_not_encoded_as_an_empty_file() {
    let script = format!("set -eu\n{RECORD}dd() {{ return 1; }}\nrecord package.json 16");
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("package.json"), "{}").unwrap();
    let result = std::process::Command::new("sh")
        .current_dir(root.path()).args(["-c", &script]).output().unwrap();
    assert!(!result.status.success());
}
