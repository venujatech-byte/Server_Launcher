//! Review and apply Dockerize file changes over SSH, checking for edits before saving.

use crate::docker::{
    dockerize_files::{file_diff, Asset, FILE_LIMIT},
    dockerize_templates::Recipe,
    quote_posix,
};
use crate::{config::SshRemoteHost, remote};
use base64::Engine as _;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

const IO_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone)]
struct Existing {
    stamp: String,
    digest: String,
    text: String,
}

impl Existing {
    fn decode(stamp: &str, digest: &str, data: &str) -> Result<Option<Self>, String> {
        if stamp == "-" && digest == "-" && data.is_empty() {
            return Ok(None);
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| "Invalid SSH file review response.")?;
        if bytes.len() as u64 > FILE_LIMIT {
            return Err("The existing Dockerize file exceeds 256 KiB.".into());
        }
        if stamp == "-" || stamp.is_empty() || digest != format!("{:x}", Sha256::digest(&bytes)) {
            return Err("The SSH file does not match its review metadata. Review it again.".into());
        }
        Ok(Some(Self {
            stamp: stamp.into(),
            digest: digest.into(),
            text: String::from_utf8(bytes).map_err(|_| "The SSH project file must be UTF-8.")?,
        }))
    }
}

#[derive(Clone)]
pub(in crate::docker) struct RemoteWriteReview {
    host: Arc<SshRemoteHost>,
    directory: Arc<str>,
    directory_id: Arc<str>,
    asset: Asset,
    original: Option<Existing>,
    proposed: String,
}

// Capture regular, unlinked files without following a replacement symlink.
const READ_FILE: &str = r#"stamp() {
    [ ! -L "$1" ] || return 1
    if [ ! -e "$1" ]; then printf '%s' -; return; fi
    [ -f "$1" ] && [ "$(stat -c %h -- "$1")" = 1 ] || return 1
    stat -c '%d:%i:%a:%s:%y:%z' -- "$1"
}
read_file() {
    before=$(stamp "$1") || return 1
    digest=-
    if [ "$before" = - ]; then return; fi
    [ "$(stat -c %s -- "$1")" -le "$limit" ] || return 1
    dd if="$1" of="$scratch" iflag=nofollow,nonblock,count_bytes count="$((limit + 1))" status=none || return 1
    [ "$(wc -c < "$scratch")" -le "$limit" ] || return 1
    [ "$(stamp "$1")" = "$before" ] || return 1
    digest=$(sha256sum < "$scratch") || return 1
    digest=${digest%% *}
}
"#;

fn enter(directory: &str) -> String {
    format!(
        "set -eu\nlimit={FILE_LIMIT}\nproject={}\n[ ! -L \"$project\" ] && cd -P -- \"$project\" || exit 1\n[ \"$(pwd -P)\" = \"$project\" ] || exit 1\n",
        quote_posix(directory),
    )
}

fn prepare_script(directory: &str, include_compose: bool) -> String {
    format!(
        "{}include_compose={}\n{READ_FILE}{}",
        enter(directory),
        u8::from(include_compose),
        r#"umask 077
scratch=$(mktemp "${TMPDIR:-/tmp}/server-launcher-review.XXXXXXXX") || exit 1
trap 'rm -f -- "$scratch"' 0
trap 'exit 125' HUP INT TERM
stat -c '%d:%i' -- .
set -- Dockerfile
if [ -e Dockerfile.dockerignore ] || [ -L Dockerfile.dockerignore ]; then
    set -- "$@" Dockerfile.dockerignore
else
    set -- "$@" .dockerignore
fi
if [ "$include_compose" = 1 ]; then
    if [ ! -e compose.yaml ] && [ ! -L compose.yaml ]; then
        for alternate in compose.yml docker-compose.yaml docker-compose.yml; do
            [ ! -e "$alternate" ] && [ ! -L "$alternate" ] || exit 4
        done
    fi
    set -- "$@" compose.yaml
fi
for file do
    read_file "$file" || exit 1
    printf '%s\t%s\t%s\t' "$file" "$before" "$digest"
    if [ "$before" != - ]; then base64 -w 0 "$scratch"; fi
    printf '\n'
done
"#,
    )
}

pub(in crate::docker) fn prepare(
    host: SshRemoteHost,
    directory: String,
    recipe: Recipe,
    cancel: &AtomicBool,
) -> Result<Vec<(Asset, RemoteWriteReview)>, String> {
    let script = prepare_script(&directory, recipe.compose.is_some());
    let output = remote::ssh_probe_output_with_limit(
        Some(&host),
        crate::docker::ssh_engine::build_docker_binary_ssh_command(&host, &script),
        IO_TIMEOUT,
        Some(cancel),
        4 * 1024 * 1024,
    )
    .map_err(|error| format!("Could not review the SSH project files: {error}"))?;
    if output.status.code() == Some(4) {
        return Err("The SSH project already has a Compose file under another name.".into());
    }
    if !output.status.success() {
        return Err("Could not review the SSH project files. Check GNU coreutils, permissions, links, and the 256 KiB file limit.".into());
    }
    let text =
        std::str::from_utf8(&output.stdout).map_err(|_| "Invalid SSH file review response.")?;
    let mut lines = text.lines();
    let directory_id: Arc<str> = lines
        .next()
        .filter(|line| {
            line.split_once(':').is_some_and(|(dev, ino)| {
                !dev.is_empty()
                    && !ino.is_empty()
                    && line
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b':')
            })
        })
        .ok_or("The SSH project did not return a file identity.")?
        .into();
    let records = lines
        .map(|line| {
            let fields = line.split('\t').collect::<Vec<_>>();
            match fields.as_slice() {
                [name, stamp, digest, text] => Ok((*name, (*stamp, *digest, *text))),
                _ => Err("Invalid SSH file review response."),
            }
        })
        .collect::<Result<HashMap<_, _>, _>>()?;
    let record = |file| {
        records
            .get(file)
            .copied()
            .ok_or("The SSH file review response was incomplete.")
    };
    let ignore = if records.contains_key(Asset::RecipeIgnore.name()) {
        Asset::RecipeIgnore
    } else {
        Asset::Ignore
    };
    let mut assets = vec![
        (Asset::Dockerfile, recipe.dockerfile),
        (ignore, recipe.ignore),
    ];
    if let Some(compose) = recipe.compose {
        assets.push((Asset::Compose, compose));
    }
    let host = Arc::new(host);
    let directory: Arc<str> = Arc::from(directory);
    assets
        .into_iter()
        .map(|(asset, proposed)| {
            if proposed.len() as u64 > FILE_LIMIT {
                return Err("The proposed Dockerize file exceeds 256 KiB.".into());
            }
            let (stamp, digest, data) = record(asset.name())?;
            let original = Existing::decode(stamp, digest, data)?;
            Ok((
                asset,
                RemoteWriteReview {
                    host: Arc::clone(&host),
                    directory: Arc::clone(&directory),
                    directory_id: Arc::clone(&directory_id),
                    asset,
                    original,
                    proposed,
                },
            ))
        })
        .collect()
}

impl RemoteWriteReview {
    pub(in crate::docker) fn diff(&self) -> Option<String> {
        file_diff(self.asset, &self.original.as_ref()?.text, &self.proposed)
    }

    pub(in crate::docker) fn apply(&self, approved: bool) -> Result<(), String> {
        let unchanged = self
            .original
            .as_ref()
            .is_some_and(|file| file.text == self.proposed);
        if self.original.is_some() && !unchanged && !approved {
            return Err("Review and approve the SSH file replacement first.".into());
        }
        let script = self.write_script(unchanged);
        let output = crate::docker::transport::capture::output(
            crate::docker::ssh_engine::build_docker_binary_ssh_command(&self.host, &script),
            IO_TIMEOUT,
            None,
            Some(self.proposed.as_bytes()),
        )
        .map_err(|_| "SSH save outcome could not be confirmed. Review the project files again before retrying.")?;
        match output.status.code() {
            Some(0) => Ok(()),
            Some(3) => Err("The SSH project or file changed after review. Review it again before saving.".into()),
            _ => Err("Could not confirm the SSH save. Check the project permissions and review the files again before retrying.".into()),
        }
    }

    fn write_script(&self, unchanged: bool) -> String {
        let (stamp, digest) = self.original.as_ref().map_or(("-", "-"), |item| {
            (item.stamp.as_str(), item.digest.as_str())
        });
        let alternates = match (self.asset, self.original.is_some()) {
            (Asset::Ignore, _) => " Dockerfile.dockerignore",
            (Asset::Compose, false) => " compose.yml docker-compose.yaml docker-compose.yml",
            _ => "",
        };
        let write = if unchanged {
            ":"
        } else if self.original.is_some() {
            // shortcut: rename cannot compare the old inode, use a conditional replacement if Linux adds one.
            "mv -fT -- \"$stage/new\" \"$file\""
        } else {
            "ln -T -- \"$stage/new\" \"$file\""
        };
        let mode = stamp.split(':').nth(2).unwrap_or("600");
        format!(
            "{}{READ_FILE}{}",
            enter(&self.directory),
            format_args!(
                r#"file={}
directory_id={}
[ "$(stat -c '%d:%i' -- .)" = "$directory_id" ] || exit 3
umask 077
stage=$(mktemp -d ./.server-launcher-dockerize.XXXXXXXX) || exit 1
scratch="$stage/original"
trap 'rm -f -- "$scratch" "$stage/new"; rmdir -- "$stage"' 0
trap 'exit 125' HUP INT TERM
head -c "$((limit + 1))" > "$stage/new"
[ "$(wc -c < "$stage/new")" -le "$limit" ] || exit 1
actual=$(sha256sum < "$stage/new") || exit 1
[ "${{actual%% *}}" = '{:x}' ] || exit 1
chmod -- {} "$stage/new"
sync -- "$stage/new"
for alternate in{alternates}; do
    [ ! -e "$alternate" ] && [ ! -L "$alternate" ] || exit 3
done
read_file "$file" || exit 3
[ "$before" = {} ] && [ "$digest" = {} ] || exit 3
[ "$(stat -c '%d:%i' -- "$project")" = "$directory_id" ] && [ ! -L "$project" ] || exit 3
{write}
"#,
                quote_posix(self.asset.name()),
                quote_posix(&self.directory_id),
                Sha256::digest(self.proposed.as_bytes()),
                quote_posix(mode),
                quote_posix(stamp),
                quote_posix(digest),
            ),
        )
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs,
        io::Write,
        process::{Command, Stdio},
    };

    #[test]
    fn ssh_save_script_rechecks_stamps_and_never_overwrites_a_new_file() {
        let root = tempfile::Builder::new()
            .prefix("SSH project's ")
            .tempdir()
            .unwrap();
        let path = root.path().join("Dockerfile");
        let directory = root.path().canonicalize().unwrap();
        let directory = directory.to_str().unwrap();
        let output = Command::new("sh")
            .args(["-c", &prepare_script(directory, false)])
            .output()
            .unwrap();
        assert!(output.status.success());
        let inspection = String::from_utf8(output.stdout).unwrap();
        let mut lines = inspection.lines();
        let host = serde_json::from_value(serde_json::json!({
            "id": "test", "name": "SSH fixture", "host": "example.invalid"
        }))
        .unwrap();
        let review = RemoteWriteReview {
            host: Arc::new(host),
            directory: directory.into(),
            directory_id: lines.next().unwrap().into(),
            asset: Asset::Dockerfile,
            original: None,
            proposed: "FROM scratch\n".into(),
        };
        let save = |payload: &[u8]| {
            let mut child = Command::new("sh")
                .args(["-c", &review.write_script(false)])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(payload)
                .unwrap();
            child.wait().unwrap()
        };
        assert!(!save(b"FROM").success());
        assert!(!path.exists());
        assert!(save(review.proposed.as_bytes()).success());
        assert_eq!(fs::read_to_string(&path).unwrap(), review.proposed);
        fs::write(&path, "FROM alpine\n").unwrap();
        assert_eq!(save(review.proposed.as_bytes()).code(), Some(3));
        assert_eq!(fs::read_to_string(&path).unwrap(), "FROM alpine\n");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
}

#[test]
fn ssh_review_checks_the_original_file_content_before_diffing() {
    let digest = format!("{:x}", Sha256::digest(b"abc"));
    assert_eq!(Existing::decode("stamp", &digest, "YWJj").unwrap().unwrap().text, "abc");
    assert!(Existing::decode("stamp", &digest, "YWJk").is_err());
    assert!(Existing::decode("-", &digest, "YWJj").is_err());
    assert!(Existing::decode("-", "-", "").unwrap().is_none());
}
