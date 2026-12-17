//! Review proposed changes and coordinate approval before writing Docker files.

use super::*;

pub(super) struct SaveFile {
    pub(super) asset: Asset,
    pub(super) review: FileReview,
    pub(super) approved: bool,
    pub(super) saved: bool,
    pub(super) pending: Option<ReviewTask<()>>,
}

pub(super) enum FileReview {
    Local(WriteReview),
    Remote(RemoteWriteReview),
}

impl SaveFile {
    pub(super) fn mark_saved(&mut self, facts: Option<&mut Facts>) {
        self.saved = true;
        let Some(facts) = facts else { return };
        match self.asset {
            Asset::Dockerfile => facts.existing_dockerfile = true,
            Asset::Ignore => facts.existing_ignore = true,
            Asset::RecipeIgnore => facts.existing_recipe_ignore = true,
            Asset::Compose => {
                facts.existing_compose = true;
                if !facts.manifests.has(self.asset.name()) {
                    facts.manifests.files.push(self.asset.name());
                    facts.manifests.files.sort_unstable();
                }
            }
        }
    }

    pub(super) fn new(asset: Asset, review: FileReview) -> Self {
        Self {
            asset,
            review,
            approved: false,
            saved: false,
            pending: None,
        }
    }
}

impl ProjectReview {
    pub(super) fn prepare_save(&mut self, root: &Path, recipe: Recipe) -> Result<(), String> {
        let ignore = if recipe.ignore == templates::EXCLUDE_ALL || root
            .join(Asset::RecipeIgnore.name())
            .symlink_metadata()
            .is_ok()
        {
            Asset::RecipeIgnore
        } else {
            Asset::Ignore
        };
        let mut files = vec![
            (Asset::Dockerfile, recipe.dockerfile),
            (ignore, recipe.ignore),
        ];
        if let Some(compose) = recipe.compose {
            files.push((Asset::Compose, compose));
        }
        self.save = files
            .into_iter()
            .map(|(asset, text)| {
                Ok(SaveFile::new(
                    asset,
                    FileReview::Local(WriteReview::prepare(root, asset, text)?),
                ))
            })
            .collect::<Result<_, String>>()?;
        Ok(())
    }

}
