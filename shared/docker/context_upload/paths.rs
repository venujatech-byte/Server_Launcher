//! Validate upload paths and open stable regular files for review.

use std::{fs::{File, Metadata, OpenOptions}, io, path::{Component, Path}};

pub(super) fn safe_path(path: &Path) -> bool {
    let mut parts = path.components();
    let valid = |part| match part {
        Component::Normal(name) => name
            .to_str()
            .is_some_and(|name| !name.contains(['\\', ':']) && !name.chars().any(char::is_control)),
        _ => false,
    };
    parts.next().is_some_and(&valid) && parts.all(valid)
}

pub(super) fn archive_path(path: &Path) -> String {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

pub(in crate::docker) fn is_link(metadata: &Metadata) -> bool {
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

pub(in crate::docker) fn open_regular(path: &Path, original: &Metadata) -> io::Result<File> {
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
