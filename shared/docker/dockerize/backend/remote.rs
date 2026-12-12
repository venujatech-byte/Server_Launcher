//! Read project metadata from the chosen SSH folder without executing project code.

use super::*;
use crate::remote::shell_quote;

pub(in crate::docker) fn detect_remote(
    host: &crate::config::SshRemoteHost,
    directory: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(String, Facts), String> {
    use crate::docker::ssh_engine::build_docker_binary_ssh_command;
    use crate::remote::ssh_probe_output_with_limit;
    use base64::Engine as _;

    let mut script = project_script(&host.remote_cwd, directory)?;
    script.push_str(
        r#"record() {
    if [ -L "$1" ] || { [ -e "$1" ] && [ ! -f "$1" ]; }; then exit 1; fi
    if [ ! -f "$1" ]; then return; fi
    printf '%s ' "$1"
    if [ "$2" -gt 0 ]; then
        [ "$(stat -c '%s' -- "$1")" -le "$2" ] || exit 1
        head -c "$(($2 + 1))" -- "$1" | base64 -w 0
    fi
    printf '\n'
}
"#,
    );
    // Leave room for the working directory, then budget for each encoded record.
    let mut max_output = 16 * 1024;
    for (file, limit) in std::iter::once(("package.json", CONFIG_LIMIT))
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
                "compose.yaml",
                "compose.yml",
                "docker-compose.yaml",
                "docker-compose.yml",
            ]
            .into_iter()
            .map(|file| (file, 0)),
        )
    {
        use std::fmt::Write as _;
        writeln!(script, "record {} {limit}", shell_quote(file)).unwrap();
        max_output += file.len() as u64 + 2 + (limit + 1).div_ceil(3) * 4;
    }
    let output = ssh_probe_output_with_limit(
        Some(host),
        build_docker_binary_ssh_command(host, &script),
        std::time::Duration::from_secs(15),
        Some(cancel),
        max_output,
    )
    .map_err(|error| format!("Could not inspect the SSH project: {error}"))?;
    if !output.status.success() {
        return Err("Could not read project metadata on the selected SSH host. Check the folder, permissions and SSH connection.".into());
    }
    let text = std::str::from_utf8(&output.stdout).map_err(|_| "Invalid SSH metadata response.")?;
    let (directory, text) = text
        .split_once('\n')
        .filter(|(path, _)| path.starts_with('/') && !path.chars().any(char::is_control))
        .ok_or("The SSH host did not return an absolute project folder.")?;
    let entries: std::collections::HashMap<_, _> = text
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect();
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
