//! Apply the effective Docker ignore file and exclude sensitive material from uploads.

use super::*;

pub(super) type IgnoreRules = Vec<(bool, regex::Regex)>;

pub(super) fn ignore_changed() -> String {
    "Docker ignore rules changed while preparing the upload. Review the context again.".into()
}

pub(super) fn effective_ignore<'a>(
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

pub(super) fn parse_ignore(content: &str) -> Result<IgnoreRules, String> {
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

pub(super) fn ignored(rules: &IgnoreRules, path: &str) -> bool {
    rules
        .iter()
        .rev()
        .find(|(_, pattern)| pattern.is_match(path))
        .is_some_and(|(include, _)| !include)
}

pub(super) fn excluded_name(name: &str) -> bool {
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

pub(super) fn contains_private_key(bytes: &[u8]) -> bool {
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
