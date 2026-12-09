//! Create the reviewed upload snapshot and reject unsafe project paths.

mod archive;
mod rules;
#[cfg(test)]
mod tests;

pub use archive::remote_prefix;
use archive::{digest, pack};
use rules::{contains_private_key, effective_ignore, excluded_name, ignore_changed, ignored,
    parse_ignore};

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
