//! Validation, regex bounds, host allowlisting, and ephemeral `--data-dir`
//! cleanup for `irori-sign-in --extension-auth`.

use std::path::{Component, Path};

use anyhow::{Context as _, Result, bail};
use regex::{Regex, RegexBuilder};

/// Maximum compiled NFA/DFA size for `--capture` regexes (256 KiB).
const CAPTURE_REGEX_SIZE_LIMIT: usize = 256 * 1024;

/// Compile `--capture` with a strict size limit so untrusted extension patterns
/// cannot trigger excessive memory allocation during compilation.
pub(crate) fn compile_capture_regex(pattern: &str) -> Result<Regex> {
    RegexBuilder::new(pattern)
        .size_limit(CAPTURE_REGEX_SIZE_LIMIT)
        .build()
        .context("invalid --capture pattern")
}

/// Extract the lowercase host from an `https://` URL without userinfo or
/// non-standard port; returns `None` for any other scheme or malformed URL.
pub(crate) fn https_host(url: &str) -> Option<String> {
    let scheme = url.get(..8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = url.get(8..)?;
    let authority = rest.split_once(['/', '?', '#']).map_or(rest, |(a, _)| a);
    if authority.is_empty() || authority.contains(['@', '\\']) {
        return None;
    }
    let host = match authority.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => return None,
        None => authority,
    };
    (!host.is_empty() && !host.chars().any(char::is_whitespace)).then(|| host.to_ascii_lowercase())
}

/// Validate a bare host entry passed in `--allow-hosts`.
pub(crate) fn is_valid_allow_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains("..")
        && !host
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | ':' | '@' | '*' | '?' | '#'))
}

/// Whether `url` is an `https://` address whose exact host is in `allow_hosts`.
pub(crate) fn extension_url_allowed(url: &str, allow_hosts: &[String]) -> bool {
    https_host(url).is_some_and(|host| allow_hosts.contains(&host))
}

/// Recursively remove a directory tree without following symlinks and without
/// invoking `std::fs::remove_dir_all`.
fn remove_dir_tree_no_follow(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            remove_dir_tree_no_follow(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    std::fs::remove_dir(dir)
}

/// Explicitly remove an ephemeral `--data-dir` in `--extension-auth` mode
/// before exiting the helper process. Refuses relative paths, `..`, top-level
/// paths, and symlinks so a malformed path cannot wipe unrelated directories.
pub(crate) fn cleanup_extension_data_dir(
    extension_auth: bool,
    data_dir: Option<&Path>,
) -> Result<()> {
    if !extension_auth {
        return Ok(());
    }
    let Some(dir) = data_dir else {
        return Ok(());
    };
    if !dir.is_absolute() || dir.components().any(|c| c == Component::ParentDir) {
        bail!("refusing to remove non-plain --data-dir {}", dir.display());
    }
    let depth = dir
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if depth < 2 {
        bail!("refusing to remove top-level --data-dir {}", dir.display());
    }
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(e).with_context(|| format!("inspecting --data-dir {}", dir.display()));
        }
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        bail!(
            "refusing to remove non-directory or symlink --data-dir {}",
            dir.display()
        );
    }
    remove_dir_tree_no_follow(dir).with_context(|| format!("removing --data-dir {}", dir.display()))
}
