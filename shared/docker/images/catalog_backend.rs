//! Read public Docker Hub repositories and tags for the selected engine.

use crate::docker::{parsers::json_rows, Engine};
use serde::Deserialize;
use std::{
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Duration,
};

#[derive(Deserialize)]
pub(super) struct Repository {
    #[serde(rename = "Name")]
    pub(super) name: String,
    #[serde(rename = "Description", default)]
    pub(super) description: String,
    #[serde(rename = "IsOfficial")]
    official: String,
}

impl Repository {
    pub(super) fn official(&self) -> bool {
        self.official == "true" || self.official == "[OK]"
    }
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    digest: Option<String>,
    #[serde(default)]
    images: Vec<Platform>,
}

#[derive(Deserialize)]
struct Platform {
    os: Option<String>,
    architecture: Option<String>,
}

pub(super) type Tags = Vec<TagChoice>;

pub(super) struct TagChoice {
    pub(super) name: String,
    pub(super) reference: String,
    pub(super) digest: Option<String>,
    pub(super) compatible: Option<bool>,
}

impl Tag {
    fn choice(self, repository: &str, platform: Option<&(String, String)>) -> TagChoice {
        let compatible = platform.and_then(|(os, arch)| {
            let mut known = self.images.iter()
                .filter_map(|p| Some((p.os.as_deref()?, p.architecture.as_deref()?)))
                .filter(|(os, arch)| *os != "unknown" && *arch != "unknown")
                .peekable();
            known.peek()?;
            Some(known.any(|platform| platform == (os.as_str(), arch.as_str())))
        });
        TagChoice {
            reference: format!("docker.io/{repository}:{}", self.name),
            name: self.name,
            digest: self.digest.filter(|digest| super::validate_id(digest).is_ok())
                .map(|digest| format!("docker.io/{repository}@{digest}")),
            compatible,
        }
    }
}

pub(super) fn search_hub(engine: &Engine, query: &str, cancel: &AtomicBool) -> Result<Vec<Repository>, String> {
    let output = engine
        .read_with_cancel(
            "search",
            &["--limit", "20", "--format", "{{json .}}", "--", query],
            Some(cancel),
        )
        .map_err(|_| {
            "Could not search Docker Hub from this engine. You can still enter an image reference."
                .to_owned()
        })?;
    let mut rows = json_rows::<Repository>(&output)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Docker returned unreadable search results.".to_owned())?;
    rows.retain(|row| canonical_repository(&row.name).is_some());
    rows.sort_by_key(|row| !row.official());
    Ok(rows)
}

pub(super) fn canonical_repository(name: &str) -> Option<String> {
    let (namespace, repo) = name.split_once('/').unwrap_or(("library", name));
    let component = |part: &str| {
        !part.is_empty()
            && part.len() <= 128
            && part.as_bytes()[0].is_ascii_alphanumeric()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
    };
    (component(namespace) && component(repo)).then(|| format!("{namespace}/{repo}"))
}

pub(super) fn tag_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && (name.as_bytes()[0].is_ascii_alphanumeric() || name.starts_with('_'))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

pub(super) fn load_tags(engine: &Engine, repository: &str, exact: Option<&str>, cancel: &AtomicBool) -> Result<Tags, String> {
    let repository = canonical_repository(repository).ok_or("Invalid Docker Hub repository.")?;
    let (namespace, name) = repository
        .split_once('/')
        .ok_or("Invalid Docker Hub repository.")?;
    let base = format!("https://hub.docker.com/v2/namespaces/{namespace}/repositories/{name}/tags");
    let url = match exact {
        Some(tag) if tag_name(tag) => format!("{base}/{tag}"),
        Some(_) => return Err("Invalid Docker tag.".into()),
        None => format!("{base}?page_size=20"),
    };
    let mut curl = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    #[cfg(windows)]
    crate::commands::hide_console(&mut curl);
    curl.args([
        "--disable",
        "--silent",
        "--show-error",
        "--fail",
        "--proto",
        "=https",
        "--max-time",
        "12",
        "--max-filesize",
        "1048576",
        "--",
        &url,
    ])
    .stdin(Stdio::null());
    let output = crate::docker::transport::capture::output(curl, Duration::from_secs(14), Some(cancel), None)
        .map_err(|_| {
            "Could not look up Docker Hub tags. Check the connection and that curl is installed."
                .to_owned()
        })?;
    if !output.status.success() {
        return Err(
            "Docker Hub did not return tags. Check the repository or exact tag and try again."
                .into(),
        );
    }
    #[derive(Deserialize)]
    struct TagPage {
        results: Vec<Tag>,
    }
    let tags = if exact.is_some() {
        serde_json::from_slice::<Tag>(&output.stdout).map(|tag| vec![tag])
    } else {
        serde_json::from_slice::<TagPage>(&output.stdout).map(|page| page.results)
    }
    .map_err(|_| "Docker Hub returned unreadable tags.".to_owned())?
    .into_iter()
    .filter(|tag| tag_name(&tag.name) && exact.is_none_or(|expected| tag.name == expected));
    // SSH discovery already used Server.Arch. Local info may use host names like x86_64.
    let platform = match engine {
        Engine::Remote(ssh) => ssh.platform.as_deref().cloned(),
        Engine::Local(_) => engine.read_with_cancel(
            "version",
            &["--format", r#"{"os":{{json .Server.Os}},"architecture":{{json .Server.Arch}}}"#],
            Some(cancel),
        ).ok().and_then(|server| engine_platform(&server)),
    };
    Ok(tags.map(|tag| tag.choice(&repository, platform.as_ref())).collect())
}

fn engine_platform(server: &str) -> Option<(String, String)> {
    let Platform { os, architecture } = serde_json::from_str(server).ok()?;
    let (os, arch) = (os?, architecture?);
    let known = |part: &str| !part.is_empty() && part != "unknown";
    (known(&os) && known(&arch)).then_some((os, arch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_catalog_paths_cannot_change_hosts_or_request_parameters() {
        assert_eq!(
            canonical_repository("nginx").as_deref(),
            Some("library/nginx")
        );
        assert_eq!(
            canonical_repository("team/test").as_deref(),
            Some("team/test")
        );
        for name in ["../nginx", "a/b/c", "repo?limit=0", "evil.test:5000/nginx"] {
            assert!(canonical_repository(name).is_none(), "{name}");
        }
        assert!(tag_name("1.29-alpine"));
        assert!(!tag_name("../latest"));
        assert!(!tag_name("tag?extra=true"));
    }

    #[test]
    fn unavailable_engine_platform_does_not_mark_tags_incompatible() {
        assert_eq!(
            engine_platform(r#"{"os":"linux","architecture":"arm64"}"#),
            Some(("linux".into(), "arm64".into()))
        );
        for output in [
            "linux/arm64",
            r#"{"os":"linux"}"#,
            r#"{"os":"linux","architecture":"unknown"}"#,
            r#"{"os":"","architecture":"arm64"}"#,
        ] {
            assert_eq!(engine_platform(output), None, "{output}");
        }
    }
}

#[test]
fn catalog_choices_bind_the_repository_and_platform_once() {
    let tag = || serde_json::from_str::<Tag>(
        r#"{"name":"alpine","digest":"invalid","images":[{"os":"linux","architecture":"arm64"}]}"#
    ).unwrap();
    let platform = ("linux".to_owned(), "arm64".to_owned());
    let choice = tag().choice("library/nginx", Some(&platform));
    assert_eq!(choice.reference, "docker.io/library/nginx:alpine");
    assert!(choice.digest.is_none());
    assert_eq!(choice.compatible, Some(true));
    assert_eq!(tag().choice("library/nginx", None).compatible, None);
}
