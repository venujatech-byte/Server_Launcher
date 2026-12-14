//! Review and apply local Dockerize file changes with explicit replacement approval.

use crate::docker::{
    context_upload::{is_link, open_regular},
    dockerize_templates::Recipe,
};
use std::{
    fs::{self, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub(in crate::docker) const FILE_LIMIT: u64 = 256 * 1024;

#[derive(Clone, Copy)]
pub(in crate::docker) enum Asset {
    Dockerfile,
    Ignore,
    RecipeIgnore,
    Compose,
}

impl Asset {
    pub(super) fn proposal(self, original: Option<&str>, generated: String) -> Result<String, String> {
        if matches!(self, Self::Ignore | Self::RecipeIgnore) {
            // Put mandatory exclusions after any project-specific negations.
            let old = original.unwrap_or_default();
            let merged = if old.is_empty() {
                generated
            } else if old.strip_suffix(&generated).is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('\n')) {
                old.to_owned()
            } else {
                let separator = if old.ends_with('\n') { "" } else { "\n" };
                format!("{old}{separator}{generated}")
            };
            if merged.len() > 64 * 1024 {
                return Err("Merged Docker ignore rules exceed the 64 KiB build limit.".into());
            }
            return Ok(merged);
        }
        if generated.len() as u64 > FILE_LIMIT {
            return Err("The proposed Dockerize file exceeds 256 KiB.".into());
        }
        Ok(generated)
    }

    pub(in crate::docker) fn name(self) -> &'static str {
        match self {
            Self::Dockerfile => "Dockerfile",
            Self::Ignore => ".dockerignore",
            Self::RecipeIgnore => "Dockerfile.dockerignore",
            Self::Compose => "compose.yaml",
        }
    }
}

struct Existing {
    text: String,
    metadata: Metadata,
}

pub(in crate::docker) struct WriteReview {
    root: PathBuf,
    root_metadata: Metadata,
    asset: Asset,
    original: Option<Existing>,
    proposed: String,
}

impl WriteReview {
    pub(in crate::docker) fn prepare(root: &Path, asset: Asset, proposed: String) -> Result<Self, String> {
        let metadata = fs::symlink_metadata(root).map_err(problem)?;
        if !metadata.is_dir() || is_link(&metadata) {
            return Err("Choose a regular project directory.".into());
        }
        let root = root.canonicalize().map_err(problem)?;
        let root_metadata = fs::symlink_metadata(&root).map_err(problem)?;
        if !root_metadata.is_dir()
            || is_link(&root_metadata)
            || !same_entry(&metadata, &root_metadata)
        {
            return Err("The project directory changed during review.".into());
        }
        let original = read_existing(&root.join(asset.name()))?;
        let proposed = asset.proposal(original.as_ref().map(|file| file.text.as_str()), proposed)?;
        let review = Self {
            root,
            root_metadata,
            asset,
            original,
            proposed,
        };
        review.check_alternate_files()?;
        Ok(review)
    }

    pub(in crate::docker) fn diff(&self) -> Option<String> {
        file_diff(self.asset, &self.original.as_ref()?.text, &self.proposed)
    }

    pub(in crate::docker) fn apply(&self, approve_replacement: bool) -> Result<(), String> {
        self.check_directory()?;
        let path = self.root.join(self.asset.name());
        let original = self.original.as_ref();
        if original.is_some_and(|original| original.text != self.proposed) && !approve_replacement {
            return Err(format!(
                "Review and approve the changes to {} first.",
                self.asset.name()
            ));
        }
        let mut staged = tempfile::NamedTempFile::new_in(&self.root).map_err(problem)?;
        staged
            .write_all(self.proposed.as_bytes())
            .map_err(problem)?;
        if let Some(original) = original {
            staged
                .as_file()
                .set_permissions(original.metadata.permissions())
                .map_err(problem)?;
        }
        staged.as_file().sync_all().map_err(problem)?;
        self.check_directory()?;
        self.check_alternate_files()?;
        if let Some(original) = original {
            let current = read_existing(&path)?;
            if !current.is_some_and(|current| {
                same_entry(&original.metadata, &current.metadata)
                    && original.metadata.modified().ok() == current.metadata.modified().ok()
                    && original.text == current.text
                    && original.metadata.permissions() == current.metadata.permissions()
            }) {
                return Err(format!(
                    "{} changed after review. Review it again.",
                    self.asset.name()
                ));
            }
            if original.text != self.proposed {
                staged.persist(path).map_err(|error| problem(error.error))?;
            }
        } else {
            staged.persist_noclobber(path).map_err(|error| {
                if error.error.kind() == io::ErrorKind::AlreadyExists {
                    format!(
                        "{} appeared after review. Review it again.",
                        self.asset.name()
                    )
                } else {
                    problem(error.error)
                }
            })?;
        }
        Ok(())
    }

    fn check_alternate_files(&self) -> Result<(), String> {
        let (names, message): (&[&str], _) = match self.asset {
            Asset::Ignore => (
                &[Asset::RecipeIgnore.name()],
                "Dockerfile.dockerignore takes precedence. Review the files again before saving.",
            ),
            Asset::Compose if self.original.is_none() => (
                &["compose.yml", "docker-compose.yaml", "docker-compose.yml"],
                "The folder already has a Compose file under another name. Review the generated compose.yaml and merge it into the existing file manually.",
            ),
            _ => return Ok(()),
        };
        for name in names {
            match self.root.join(name).symlink_metadata() {
                Ok(_) => return Err(message.into()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(problem(error)),
            }
        }
        Ok(())
    }

    fn check_directory(&self) -> Result<(), String> {
        let metadata = fs::symlink_metadata(&self.root).map_err(problem)?;
        if !metadata.is_dir() || is_link(&metadata) || !same_entry(&self.root_metadata, &metadata) {
            return Err("The project directory changed after review.".into());
        }
        Ok(())
    }
}

pub(in crate::docker) fn file_diff(asset: Asset, before: &str, proposed: &str) -> Option<String> {
    if before == proposed {
        return None;
    }
    let name = asset.name();
    let old_lines = before.lines().count();
    let new_lines = proposed.lines().count();
    let old_start = usize::from(old_lines != 0);
    let new_start = usize::from(new_lines != 0);
    let mut diff = format!(
        "--- {name} (existing)\n+++ {name} (proposed)\n@@ -{old_start},{old_lines} +{new_start},{new_lines} @@\n"
    );
    for (prefix, text) in [('-', before), ('+', proposed)] {
        for line in text.split_inclusive('\n') {
            diff.push(prefix);
            diff.push_str(line);
            if !line.ends_with('\n') {
                diff.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
    Some(diff)
}

fn same_entry(before: &Metadata, after: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        before.dev() == after.dev() && before.ino() == after.ino()
    }
    #[cfg(windows)]
    {
        before.created().ok() == after.created().ok()
    }
}

fn read_existing(path: &Path) -> Result<Option<Existing>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(problem(error)),
    };
    if !metadata.is_file() || is_link(&metadata) || metadata.len() > FILE_LIMIT {
        return Err(format!(
            "{} must be a regular file no larger than 256 KiB.",
            path.display()
        ));
    }
    let mut text = String::new();
    open_regular(path, &metadata)
        .map_err(problem)?
        .take(FILE_LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(problem)?;
    if text.len() as u64 > FILE_LIMIT {
        return Err("The existing Dockerize file exceeds 256 KiB.".into());
    }
    Ok(Some(Existing { text, metadata }))
}

pub(in crate::docker) struct TempRecipe(tempfile::TempDir);

impl TempRecipe {
    pub(in crate::docker) fn new(recipe: &Recipe) -> Result<Self, String> {
        let folder = tempfile::tempdir().map_err(problem)?;
        let files = [
            (Asset::Dockerfile, Some(recipe.dockerfile.as_str())),
            (Asset::RecipeIgnore, Some(recipe.ignore.as_str())),
            (Asset::Compose, recipe.compose.as_deref()),
        ];
        for (asset, contents) in files {
            if let Some(contents) = contents {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(folder.path().join(asset.name()))
                    .map_err(problem)?
                    .write_all(contents.as_bytes())
                    .map_err(problem)?;
            }
        }
        Ok(Self(folder))
    }

    pub(in crate::docker) fn directory(&self) -> &Path {
        self.0.path()
    }
}

fn problem(error: io::Error) -> String {
    format!("Could not prepare or save Dockerize files: {error}")
}

#[cfg(test)]
mod tests;
