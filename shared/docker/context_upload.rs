use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 12_000;

pub struct Manifest {
    archive: tempfile::NamedTempFile,
    pub files: Vec<String>,
    pub bytes: u64,
    pub(super) archive_bytes: u64,
    pub excluded: usize,
    pub digest: String,
    pub dockerfile: String,
    pub preview: String,
}

impl Manifest {
    pub fn open(&self) -> io::Result<File> {
        self.archive.reopen()
    }

    pub fn review(root: &Path, dockerfile: &str, cancel: &AtomicBool) -> Result<Self, String> {
        Self::snapshot(root, dockerfile, None, cancel)
    }

    pub(super) fn review_recipe(
        root: &Path,
        recipe: &super::dockerize_templates::Recipe,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        Self::snapshot(
            root,
            "Dockerfile",
            Some((&recipe.dockerfile, &recipe.ignore)),
            cancel,
        )
    }

    fn snapshot(
        root: &Path,
        dockerfile: &str,
        generated: Option<(&str, &str)>,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let root_info = fs::symlink_metadata(root).map_err(describe)?;
        if is_link(&root_info) || !root_info.is_dir() {
            return Err("Choose a real local directory for the upload.".into());
        }
        let root = root.canonicalize().map_err(describe)?;
        let wanted = Path::new(dockerfile);
        if !safe_path(wanted) {
            return Err("Choose a Dockerfile path inside the local project folder.".into());
        }
        let snapshot = tempfile::tempdir().map_err(describe)?;
        if snapshot
            .path()
            .canonicalize()
            .map_err(describe)?
            .starts_with(&root)
        {
            return Err(
                "Choose a project folder that does not contain the local temporary directory."
                    .into(),
            );
        }
        let dockerfile_ignore = PathBuf::from(format!("{dockerfile}.dockerignore"));
        let root_ignore = Path::new(".dockerignore");
        let (ignore_path, ignore_text) = effective_ignore(&root, &dockerfile_ignore)?;
        let mut rules = parse_ignore(ignore_text.as_deref().unwrap_or_default())?;
        let mut files = Vec::new();
        let mut bytes = 0;
        let mut excluded = 0;
        let mut entries = 0;
        let mut preview = None;
        if let Some((recipe, ignore)) = generated {
            rules.extend(parse_ignore(ignore)?);
            for (path, content) in [(wanted, recipe), (dockerfile_ignore.as_path(), ignore)] {
                fs::write(snapshot.path().join(path), content).map_err(describe)?;
                files.push(archive_path(path));
                bytes += content.len() as u64;
            }
            preview = Some(recipe.to_owned());
        }
        let mut dirs = vec![PathBuf::new()];
        while let Some(relative) = dirs.pop() {
            check_cancel(cancel)?;
            let source = root.join(&relative);
            if is_link(&fs::symlink_metadata(&source).map_err(describe)?)
                || !source.canonicalize().map_err(describe)?.starts_with(&root)
            {
                return Err("The project contains a linked or moved directory.".into());
            }
            for child in fs::read_dir(source).map_err(describe)? {
                check_cancel(cancel)?;
                entries += 1;
                if entries > MAX_ENTRIES {
                    return Err("The upload context exceeds 12,000 entries.".into());
                }
                let child = child.map_err(describe)?;
                let name = child.file_name();
                let name = name
                    .to_str()
                    .ok_or("An upload path contains an unsupported file name.")?;
                let path = relative.join(name);
                if !safe_path(&path) {
                    return Err(format!("Unsafe upload path: {}.", path.display()));
                }
                if generated.is_some()
                    && (path == wanted || path == dockerfile_ignore || path == root_ignore)
                {
                    excluded += 1;
                    continue;
                }
                if path == dockerfile_ignore && path != ignore_path {
                    return Err(ignore_changed());
                }
                let meta = fs::symlink_metadata(child.path()).map_err(describe)?;
                if is_link(&meta) {
                    return Err(format!(
                        "Remove the link from the build context: {}.",
                        path.display()
                    ));
                }
                if excluded_name(name) {
                    excluded += 1;
                    continue;
                }
                if meta.is_dir() {
                    if !ignored(&rules, &archive_path(&path)) {
                        fs::create_dir_all(snapshot.path().join(&path)).map_err(describe)?;
                    }
                    dirs.push(path);
                    continue;
                }
                if !meta.is_file() {
                    return Err(format!("Unsupported upload entry: {}.", path.display()));
                }
                if path != wanted && path != ignore_path && ignored(&rules, &archive_path(&path)) {
                    excluded += 1;
                    continue;
                }
                if meta.len() > MAX_FILE {
                    return Err(format!(
                        "An upload file exceeds 32 MiB: {}.",
                        path.display()
                    ));
                }
                if !child
                    .path()
                    .canonicalize()
                    .map_err(describe)?
                    .starts_with(&root)
                {
                    return Err("An upload file resolved outside the project folder.".into());
                }
                let file = open_regular(&child.path(), &meta).map_err(describe)?;
                let mut content = Vec::new();
                file.take(MAX_FILE + 1)
                    .read_to_end(&mut content)
                    .map_err(describe)?;
                if content.len() as u64 > MAX_FILE {
                    return Err(format!(
                        "An upload file exceeds 32 MiB: {}.",
                        path.display()
                    ));
                }
                if path == ignore_path
                    && ignore_text.as_deref().map(str::as_bytes) != Some(content.as_slice())
                {
                    return Err(ignore_changed());
                }
                if contains_private_key(&content) {
                    excluded += 1;
                    continue;
                }
                bytes += content.len() as u64;
                if bytes > MAX_TOTAL {
                    return Err("The upload context exceeds 512 MiB.".into());
                }
                if path == wanted {
                    preview = Some(
                        String::from_utf8_lossy(&content[..content.len().min(64 * 1024)])
                            .into_owned(),
                    );
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(snapshot.path().join(parent)).map_err(describe)?;
                }
                let mut target = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(snapshot.path().join(&path))
                    .map_err(describe)?;
                target.write_all(&content).map_err(describe)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    target
                        .set_permissions(fs::Permissions::from_mode(
                            0o600 | (meta.permissions().mode() & 0o111),
                        ))
                        .map_err(describe)?;
                }
                files.push(archive_path(&path));
            }
        }
        let preview =
            preview.ok_or("The selected Dockerfile is missing or excluded from the upload.")?;
        if effective_ignore(&root, &dockerfile_ignore)? != (ignore_path, ignore_text) {
            return Err(ignore_changed());
        }
        files.sort_unstable();
        let archive = tempfile::NamedTempFile::new().map_err(describe)?;
        pack(snapshot.path(), &archive, cancel)?;
        let archive_bytes = archive.as_file().metadata().map_err(describe)?.len();
        let digest = digest(archive.reopen().map_err(describe)?, cancel)?;
        Ok(Self {
            archive,
            files,
            bytes,
            archive_bytes,
            excluded,
            digest,
            dockerfile: dockerfile.into(),
            preview,
        })
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err("Upload review canceled.".into())
    } else {
        Ok(())
    }
}

fn describe(error: io::Error) -> String {
    format!("Could not prepare the upload: {error}")
}

fn safe_path(path: &Path) -> bool {
    let mut parts = path.components();
    let valid = |part| match part {
        Component::Normal(name) => name
            .to_str()
            .is_some_and(|name| !name.contains(['\\', ':']) && !name.chars().any(char::is_control)),
        _ => false,
    };
    parts.next().is_some_and(&valid) && parts.all(valid)
}

fn archive_path(path: &Path) -> String {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

type IgnoreRules = Vec<(bool, regex::Regex)>;

fn ignore_changed() -> String {
    "Docker ignore rules changed while preparing the upload. Review the context again.".into()
}

fn effective_ignore<'a>(
    root: &Path,
    dockerfile_ignore: &'a Path,
) -> Result<(&'a Path, Option<String>), String> {
    if let Some(text) = load_ignore(root, dockerfile_ignore)? {
        return Ok((dockerfile_ignore, Some(text)));
    }
    let root_ignore = Path::new(".dockerignore");
    Ok((root_ignore, load_ignore(root, root_ignore)?))
}

fn load_ignore(root: &Path, path: &Path) -> Result<Option<String>, String> {
    let full = root.join(path);
    let metadata = match fs::symlink_metadata(&full) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(describe(error)),
    };
    if !metadata.is_file()
        || is_link(&metadata)
        || metadata.len() > 64 * 1024
        || !full.canonicalize().map_err(describe)?.starts_with(root)
    {
        return Err(
            "The Docker ignore file must be a regular UTF-8 file inside the project, up to 64 KiB."
                .into(),
        );
    }
    let mut content = String::new();
    open_regular(&full, &metadata)
        .map_err(describe)?
        .take(64 * 1024 + 1)
        .read_to_string(&mut content)
        .map_err(describe)?;
    if content.len() > 64 * 1024 {
        return Err("The Docker ignore file exceeds 64 KiB.".into());
    }
    Ok(Some(content))
}

fn parse_ignore(content: &str) -> Result<IgnoreRules, String> {
    let mut result = Vec::new();
    for (index, line) in content.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.starts_with('#') {
            continue;
        }
        let line = line.trim();
        if line.is_empty() || line == "." {
            continue;
        }
        let (include, pattern) = line
            .strip_prefix('!')
            .map_or((false, line), |pattern| (true, pattern.trim()));
        let pattern = pattern.trim_matches('/');
        if pattern.is_empty()
            || pattern.contains(['[', ']', '\\'])
            || pattern
                .split('/')
                .any(|part| part == ".." || part == "." || part.is_empty())
        {
            // shortcut: refuse unhandled Docker ignore syntax before upload, add full pattern parity when needed.
            return Err(format!(
                "Upload cannot safely apply Docker ignore rule {}.",
                index + 1
            ));
        }
        let mut expression = String::from("^");
        let mut parts = pattern.chars().peekable();
        while let Some(ch) = parts.next() {
            match ch {
                '*' if parts.peek() == Some(&'*') => {
                    parts.next();
                    if parts.peek() == Some(&'/') {
                        parts.next();
                        expression.push_str("(?:.*/)?");
                    } else {
                        expression.push_str(".*");
                    }
                }
                '*' => expression.push_str("[^/]*"),
                '?' => expression.push_str("[^/]"),
                _ => expression.push_str(&regex::escape(&ch.to_string())),
            }
        }
        expression.push_str("(?:/.*)?$");
        result.push((
            include,
            regex::Regex::new(&expression)
                .map_err(|_| format!("Invalid Docker ignore rule {}.", index + 1))?,
        ));
    }
    Ok(result)
}

fn ignored(rules: &IgnoreRules, path: &str) -> bool {
    rules
        .iter()
        .rev()
        .find(|(_, pattern)| pattern.is_match(path))
        .is_some_and(|(include, _)| !include)
}

fn excluded_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        ".git"
            | ".hg"
            | ".svn"
            | ".ssh"
            | ".aws"
            | ".azure"
            | ".gnupg"
            | ".kube"
            | ".docker"
            | ".npm"
            | ".cargo"
            | ".cache"
            | ".idea"
            | "node_modules"
            | "vendor"
            | ".venv"
            | "venv"
            | "target"
            | "dist"
            | "build"
            | "out"
            | ".next"
            | ".nuxt"
            | ".output"
            | "coverage"
            | "__pycache__"
            | "credentials"
            | "secrets"
            | ".env"
            | ".envrc"
            | ".npmrc"
            | ".yarnrc"
            | ".yarnrc.yml"
            | "pip.conf"
            | "settings.xml"
            | ".pypirc"
            | ".netrc"
            | ".git-credentials"
            | "id_rsa"
            | "id_dsa"
            | "id_ecdsa"
            | "id_ed25519"
            | "authorized_keys"
            | "known_hosts"
    ) || name.starts_with(".env.")
        || name.ends_with(".env")
        || name.starts_with("credentials.")
        || name.starts_with("secrets.")
        || name.starts_with("service-account")
        || name.starts_with("service_account")
        || name.contains("private-key")
        || [
            ".pem",
            ".key",
            ".p12",
            ".pfx",
            ".jks",
            ".kdbx",
            ".ppk",
            ".keystore",
            ".tfstate",
        ]
        .iter()
        .any(|extension| name.ends_with(extension))
}

fn contains_private_key(bytes: &[u8]) -> bool {
    // Reject common serialized credentials even under an ordinary filename.
    bytes.split(|byte| *byte == b'\n').any(|line| {
        const MARKERS: &[&[u8]] = &[
            b"PRIVATE KEY-----",
            b"PuTTY-User-Key-File-",
            b"\"private_key\"",
            b"\"client_secret\"",
            b"\"refresh_token\"",
            b"aws_secret_access_key",
        ];
        MARKERS.iter().any(|marker| {
            line.windows(marker.len())
                .any(|part| part.eq_ignore_ascii_case(marker))
        })
    })
}

pub(super) fn is_link(metadata: &Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

pub(super) fn open_regular(path: &Path, original: &Metadata) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    let stable = metadata.is_file()
        && !is_link(&metadata)
        && original.len() == metadata.len()
        && original.modified()? == metadata.modified()?;
    #[cfg(unix)]
    let stable = {
        use std::os::unix::fs::MetadataExt;
        stable
            && metadata.nlink() == 1
            && metadata.dev() == original.dev()
            && metadata.ino() == original.ino()
    };
    if !stable {
        return Err(io::Error::other(
            "An upload file changed or is linked. Review the context again.",
        ));
    }
    Ok(file)
}

fn pack(root: &Path, archive: &tempfile::NamedTempFile, cancel: &AtomicBool) -> Result<(), String> {
    let output = archive.as_file().try_clone().map_err(describe)?;
    let mut command = Command::new("tar");
    command
        .current_dir(root)
        .env_remove("TAR_OPTIONS")
        .args(["-cf", "-", "--", "."])
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start local tar: {error}"))?;
    let start = Instant::now();
    loop {
        if cancel.load(Ordering::Acquire) || start.elapsed() >= Duration::from_secs(60) {
            super::stop_stream(&mut child);
            return Err("Preparing the upload was canceled or timed out.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("Local tar could not package the reviewed context.".into()),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(error) => {
                super::stop_stream(&mut child);
                return Err(describe(error));
            }
        }
    }
}

fn digest(mut file: File, cancel: &AtomicBool) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        check_cancel(cancel)?;
        let count = file.read(&mut buffer).map_err(describe)?;
        if count == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&buffer[..count]);
    }
}

pub fn remote_prefix(digest: &str) -> String {
    format!(
        r#"unset TAR_OPTIONS
umask 077
stage=$(mktemp -d "${{TMPDIR:-/tmp}}/server-launcher-context.XXXXXXXX") || exit 1
trap 'rm -rf -- "$stage"' 0
trap 'exit 125' HUP INT TERM
cat > "$stage/context.tar" || exit 1
actual=$(sha256sum -- "$stage/context.tar") || exit 1
if [ "${{actual%% *}}" != {} ]; then
    printf '%s\n' 'Build context checksum did not match.' >&2
    exit 1
fi
mkdir -- "$stage/context" || exit 1
tar --no-same-owner -xf "$stage/context.tar" -C "$stage/context" || exit 1
cd -- "$stage/context" || exit 1
"#,
        super::quote_posix(digest)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_rejects_unsafe_names_and_filters_common_secrets() {
        for path in [
            "../Dockerfile",
            "/Dockerfile",
            "nested/../Dockerfile",
            "a\\b",
        ] {
            assert!(!safe_path(Path::new(path)), "{path}");
        }
        assert!(safe_path(Path::new("source files/Dockerfile")));
        for name in [
            ".env.production",
            ".git",
            "node_modules",
            "dist",
            ".aws",
            "secrets.json",
            "private.pem",
        ] {
            assert!(excluded_name(name), "{name}");
        }
        assert!(!excluded_name("Dockerfile"));
        assert!(contains_private_key(
            b"something\n-----BEGIN OPENSSH PRIVATE KEY-----\n"
        ));
    }

    #[test]
    fn ignore_rules_apply_before_upload_and_honor_ordered_exceptions() {
        let rules = parse_ignore("**/*.log\nprivate/\n!private/example.txt").unwrap();
        assert!(ignored(&rules, "a/b/trace.log"));
        assert!(ignored(&rules, "trace.log"));
        assert!(ignored(&rules, "private/token.txt"));
        assert!(!ignored(&rules, "private/example.txt"));
        assert!(parse_ignore("[ab].txt").is_err());
    }

    #[test]
    fn manual_upload_archives_the_effective_ignore_rules_used_by_review() {
        let root = tempfile::tempdir().unwrap();
        let ignore = "Dockerfile.dockerignore";
        for (name, text) in [
            ("Dockerfile", "FROM scratch\n"),
            (".dockerignore", "included.txt\n"),
            (ignore, "excluded.txt\n"),
            ("excluded.txt", "do not upload\n"),
            ("included.txt", "upload\n"),
        ] {
            fs::write(root.path().join(name), text).unwrap();
        }
        let upload = Manifest::review(root.path(), "Dockerfile", &AtomicBool::new(false)).unwrap();
        assert_eq!(
            upload.files,
            [".dockerignore", "Dockerfile", ignore, "included.txt"]
        );
        fs::write(root.path().join(ignore), "included.txt\n").unwrap();
        let output = Command::new("tar")
            .args(["-xOf", "-", "./Dockerfile.dockerignore"])
            .stdin(Stdio::from(upload.open().unwrap()))
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"excluded.txt\n");
    }

    #[test]
    fn generated_upload_keeps_project_files_and_respects_existing_exclusions() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("Dockerfile"), "FROM alpine\n").unwrap();
        fs::write(root.path().join(".dockerignore"), "personal.txt\n").unwrap();
        for name in ["personal.txt", ".env.local", "main.js"] {
            fs::write(root.path().join(name), "fixture data\n").unwrap();
        }
        let recipe = super::super::dockerize_templates::Recipe {
            dockerfile: "FROM scratch\n".into(),
            ignore: "**/.env*\n".into(),
            compose: None,
            warning: None,
        };
        let upload =
            Manifest::review_recipe(root.path(), &recipe, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            upload.files,
            ["Dockerfile", "Dockerfile.dockerignore", "main.js"]
        );
        assert_eq!(upload.preview, recipe.dockerfile);
        assert_eq!(
            fs::read_to_string(root.path().join("Dockerfile")).unwrap(),
            "FROM alpine\n"
        );
        assert_eq!(
            fs::read_to_string(root.path().join(".dockerignore")).unwrap(),
            "personal.txt\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn manifest_stops_before_archiving_a_symlink() {
        let root = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/missing", root.path().join("link")).unwrap();
        let result = Manifest::review(root.path(), "Dockerfile", &AtomicBool::new(false));
        assert!(result.err().unwrap().contains("Remove the link"));
    }
}
