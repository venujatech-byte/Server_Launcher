//! Batch a resource list and its container attachments over one SSH session.

use super::{sudo::Access, DockerCommand, Engine, ProbeFailure, SshDockerFailure, CLEARED_DOCKER_ENV};
use std::sync::atomic::AtomicBool;

pub(super) const LIST_SEPARATOR: &str = "\x1d\n";
const SEPARATOR: &str = "\x1e\n";
const FAILED: &str = "\x1efailed\n";

pub(super) struct InventoryRead<'a> {
    pub rows: &'a str,
    pub attachments: Option<(&'a str, &'a str)>,
}

pub(super) const CONTAINER_IDS: [&str; 4] = ["--all", "--no-trunc", "--format", "{{json .ID}}"];

pub(super) fn remote_containers<T>(
    engine: &Engine, cancel: &AtomicBool, args: &[&str], format: &str,
    verify: impl FnOnce(&str, &[String]) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let output = remote_batch(engine, cancel, || {
        let ps = DockerCommand::new(engine.target(), "ps").args(args.iter().copied());
        inspection_script(engine, "", ps, format)
    })?;
    output.map(|output| {
        let (ids, rows) = container_sections(&output)?;
        verify(rows, &super::parsers::resource_ids(ids)?)
    }).transpose()
}

fn container_sections(output: &str) -> Result<(&str, &str), String> {
    let snapshot = split_snapshot(output)?;
    if !snapshot.rows.is_empty() {
        return Err("Unexpected output before the container inventory.".into());
    }
    snapshot.attachments.ok_or_else(|| "Incomplete container inspection.".into())
}

pub(super) fn remote_snapshot(
    engine: &Engine,
    list: DockerCommand,
    inspect_list: Option<DockerCommand>,
    inspect_format: &str,
    cancel: &AtomicBool,
) -> Result<Option<String>, String> {
    remote_batch(engine, cancel, || snapshot_script(engine, list, inspect_list, inspect_format))
}

pub(super) fn remote_batch(
    engine: &Engine,
    cancel: &AtomicBool,
    script: impl FnOnce() -> String,
) -> Result<Option<String>, String> {
    let Engine::Remote(ssh) = engine else {
        return Ok(None);
    };
    // A password-backed askpass session authorizes one Docker command at a time.
    if matches!(engine.target().access, Access::Password(_)) {
        return Ok(None);
    }
    let command = script();
    snapshot_result(ssh.probe_script(&command, Some(cancel)))
}

fn snapshot_result(result: Result<Vec<u8>, SshDockerFailure>) -> Result<Option<String>, String> {
    // A combined read has one deadline and output limit for the whole batch.
    if matches!(result, Err(SshDockerFailure::ReadTimeout | SshDockerFailure::Docker(ProbeFailure::OutputLimit))) {
        return Ok(None);
    }
    let bytes = result.map_err(super::engine::read_failure)?;
    String::from_utf8(bytes).map(Some).map_err(|_| "Docker returned unreadable inventory.".into())
}

fn snapshot_script(
    engine: &Engine,
    list: DockerCommand,
    inspect_list: Option<DockerCommand>,
    inspect_format: &str,
) -> String {
    let ps = DockerCommand::new(engine.target(), "ps").args(CONTAINER_IDS);
    let list = if let Some(inspect_list) = inspect_list {
        format!(
            r#"inspect_list() {{ {} "$@"; }}
ids=$({}) || exit "$?"
printf '%s\n\035\n' "$ids"
if [ -z "$ids" ]; then
    printf '\036\n\036\n'
    exit 0
fi
inspect_ids 16 inspect_list || exit "$?""#,
            inspect_list.to_posix_shell(),
            list.to_posix_shell(),
        )
    } else {
        // FD 3 streams rows to SSH. FD 4 captures only the producer status, since POSIX
        // pipelines report the last command's status even if Docker failed mid-list.
        format!(
            r#"exec 3>&1
state=$(
    exec 4>&1
    {{ {}; printf '%s' "$?" >&4; }} | {{
        if IFS= read -r first || [ -n "$first" ]; then
            printf '%s\n' "$first" >&3 && cat >&3 || exit 1
            printf rows
        fi
    }}
) || exit 1
exec 3>&-
case "$state" in
    0) printf '\036\n\036\n'; exit 0 ;;
    0rows) ;;
    *) exit "${{state%rows}}" ;;
esac"#,
            list.to_posix_shell(),
        )
    };
    let mut script = inspection_script(engine, &list, ps, inspect_format);
    script.push_str(r" || printf '\036failed\n'");
    script
}

pub(super) fn inspection_script(
    engine: &Engine, list: &str, ps: DockerCommand, inspect_format: &str,
) -> String {
    let inspect = DockerCommand::new(engine.target(), "container").args([
        "inspect",
        "--format",
        inspect_format,
        "--",
    ]);
    format!(
        r#"unset {}
set -f
inspect_ids() {{
    limit=$1
    inspect=$2
    set --
    for record in $ids; do
        case "$record" in '"'*'"') ;; *) return 1 ;; esac
        id=${{record#\"}}
        id=${{id%\"}}
        case "$id" in *[!0-9a-f]*) return 1 ;; esac
        [ "${{#id}}" -eq 64 ] || return 1
        set -- "$@" "$id"
        if [ "$#" -eq "$limit" ]; then
            "$inspect" "$@" || return 1
            set --
        fi
    done
    if [ "$#" -ne 0 ]; then
        "$inspect" "$@" || return 1
    fi
}}
{list}
printf '\036\n'
inspect_container() {{ {} "$@"; }}
read_attachments() {{
    ids=$({}) || return 1
    printf '%s\n\036\n' "$ids"
    inspect_ids 64 inspect_container
}}
read_attachments"#,
        CLEARED_DOCKER_ENV.join(" "),
        inspect.to_posix_shell(),
        ps.to_posix_shell(),
    )
}

pub(super) fn split_snapshot(output: &str) -> Result<InventoryRead<'_>, String> {
    let (rows, rest) = output
        .split_once(SEPARATOR)
        .ok_or("Docker returned an incomplete inventory.")?;
    let attachments = if rest.ends_with(FAILED) {
        None
    } else {
        let (ids, inspected) = rest
            .split_once(SEPARATOR)
            .ok_or("Docker returned incomplete attachments.")?;
        Some((ids, inspected))
    };
    Ok(InventoryRead { rows, attachments })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::EngineTarget;

    #[test]
    fn oversize_or_timed_out_snapshots_fall_back_to_separate_reads() {
        assert!(snapshot_result(Err(SshDockerFailure::Docker(ProbeFailure::OutputLimit))).unwrap().is_none());
        assert!(snapshot_result(Err(SshDockerFailure::ReadTimeout)).unwrap().is_none());
        assert!(snapshot_result(Err(SshDockerFailure::Transport("disconnected".into()))).is_err());
        assert!(snapshot_result(Ok(vec![0xff])).is_err());
        assert!(split_snapshot("").is_err());
    }

    #[test]
    fn batched_inventory_keeps_the_engine_failure_reason() {
        let failure = |reason: &str| {
            crate::docker::SshDockerFailure::Docker(
                crate::docker::ProbeFailure::DaemonUnavailable(reason.into()),
            )
        };
        let timeout = "Docker command exceeded the engine deadline.";
        assert_eq!(crate::docker::engine::read_failure(failure(timeout)), timeout);
    }

    #[test]
    fn inventory_batches_keep_listing_and_attachment_results_separate() {
        let output = format!("rows\n{SEPARATOR}ids\n{SEPARATOR}inspected\n");
        let full = split_snapshot(&output).unwrap();
        assert_eq!(full.rows.as_ptr(), output.as_ptr());
        assert_eq!(full.rows, "rows\n");
        assert_eq!(
            full.attachments,
            Some(("ids\n", "inspected\n"))
        );
        assert!(split_snapshot(&format!(
            "rows\n{SEPARATOR}ids\n{SEPARATOR}partial\n{FAILED}"
        ))
        .unwrap()
        .attachments
        .is_none());
        assert!(split_snapshot("rows without separator").is_err());
        let engine =
            Engine::Local(EngineTarget::endpoint("unix:///path with spaces/docker.sock").unwrap());
        let script = snapshot_script(
            &engine,
            DockerCommand::new(engine.target(), "images"),
            None,
            "{{json .}}",
        );
        assert!(script.contains("'--host' 'unix:///path with spaces/docker.sock'"));
        assert!(script.contains(r#"case "$id" in *[!0-9a-f]*) return 1 ;; esac"#));
    }

    #[cfg(unix)]
    #[test]
    fn streamed_lists_distinguish_empty_success_from_failure() {
        let engine = Engine::Local(EngineTarget::endpoint("unix:///var/run/docker.sock").unwrap());
        let script = snapshot_script(
            &engine, DockerCommand::new(engine.target(), "images"), None, "{{json .}}",
        );
        let run = |list: &str| {
            let mock = format!(r#"docker() {{ [ "$3" = images ] || return 73; {list}; }}"#);
            std::process::Command::new("sh")
                .args(["-c", &format!("{mock}\n{script}")])
                .output().unwrap()
        };
        let empty = run("return 0");
        assert!(empty.status.success());
        assert_eq!(empty.stdout, b"\x1e\n\x1e\n");
        let rows = run(r#"printf '%s\n' 'a\b' 'second'"#);
        assert!(rows.status.success());
        let snapshot = split_snapshot(std::str::from_utf8(&rows.stdout).unwrap()).unwrap();
        assert_eq!(snapshot.rows, "a\\b\nsecond\n");
        assert!(snapshot.attachments.is_none());
        let single = run("printf last");
        assert!(single.stdout.starts_with(b"last\n"));
        assert_eq!(run("return 127").status.code(), Some(127));
        assert!(!run("echo partial; return 1").status.success());
    }

    #[cfg(unix)]
    #[test]
    fn an_empty_batched_network_list_skips_attachment_commands() {
        let engine = Engine::Local(EngineTarget::endpoint("unix:///var/run/docker.sock").unwrap());
        let script = snapshot_script(
            &engine,
            DockerCommand::new(engine.target(), "network").arg("ls"),
            Some(DockerCommand::new(engine.target(), "network").arg("inspect")),
            "{{json .}}",
        );
        let mock = r#"docker() { [ "$3" = network ] && [ "$4" = ls ] || exit 73; }"#;
        let output = std::process::Command::new("sh")
            .args(["-c", &format!("{mock}\n{script}")])
            .output().unwrap();
        assert!(output.status.success());
        let snapshot = split_snapshot(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
        assert_eq!(snapshot.rows.split_once(LIST_SEPARATOR), Some(("\n", "")));
        assert_eq!(snapshot.attachments, Some(("", "")));
    }
}

#[test]
fn standalone_inspection_requires_a_complete_snapshot() {
    assert_eq!(container_sections("\x1e\n\n\x1e\n").unwrap(), ("\n", ""));
    assert!(container_sections("prefix\x1e\n\n\x1e\n").is_err());
    assert!(container_sections("\x1e\nids\x1e\npartial\x1efailed\n").is_err());
    assert!(container_sections("\x1e\nids").is_err());
}
