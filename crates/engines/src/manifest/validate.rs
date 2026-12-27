//! Validation helpers for [`EngineManifest`] and its [`Source`] entries.

use anyhow::{Context as _, Result, bail};

use super::{Arg, EngineManifest, OptionKind, Source, is_safe_relative_path};

/// Normalize a forge host (either a bare hostname like `gitlab.com` or an
/// `https://host[:port]` origin) into `https://host[:port]`. Rejects
/// non-HTTPS schemes, credentials, paths, queries, and empty hosts.
pub fn normalize_https_host(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        bail!("forge host cannot be empty");
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&candidate).context("invalid forge host")?;
    if parsed.scheme() != "https" {
        bail!("forge host must use https");
    }
    let Some(host) = parsed.host_str() else {
        bail!("forge host has no hostname");
    };
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || (parsed.path() != "/" && !parsed.path().is_empty())
    {
        bail!("forge host must be an origin without path, credentials, or query");
    }
    Ok(match parsed.port() {
        Some(port) => format!("https://{host}:{port}"),
        None => format!("https://{host}"),
    })
}

fn validate_https_url(raw: &str, label: &str, engine_id: &str) -> Result<()> {
    let parsed =
        url::Url::parse(raw).with_context(|| format!("{engine_id}: invalid {label} URL"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("{engine_id}: {label} URL cannot contain credentials");
    }
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        bail!("{engine_id}: {label} URL must use https");
    }
    Ok(())
}

fn validate_repo_slug(slug: &str, label: &str, engine_id: &str) -> Result<()> {
    if slug.is_empty()
        || !slug.contains('/')
        || slug.starts_with('/')
        || slug.ends_with('/')
        || slug
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '?' | '#' | '@' | ':'))
    {
        bail!("{engine_id}: invalid {label}");
    }
    Ok(())
}

pub(super) fn validate_manifest(m: &EngineManifest) -> Result<()> {
    if m.id.is_empty()
        || !m
            .id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        bail!(
            "engine id {:?} must be lower-case letters, digits and dashes",
            m.id
        );
    }
    let ids: Vec<&str> = m.options.iter().map(|o| o.id.as_str()).collect();
    for option in &m.options {
        if option.kind == OptionKind::Choice && option.choices.is_empty() {
            bail!("{}: choice option {} has no choices", m.id, option.id);
        }
        if let Some(other) = &option.visible_when.option
            && !ids.contains(&other.as_str())
        {
            bail!(
                "{}: option {} depends on unknown option {other}",
                m.id,
                option.id
            );
        }
    }
    check_args(&m.launch.args, &ids, &m.id)?;
    if !m.homepage.is_empty() {
        validate_https_url(&m.homepage, "homepage", &m.id)?;
    }
    for source in &m.sources {
        validate_source(source, &m.id)?;
    }
    validate_bios_layout(m)?;
    if let Some(layout) = &m.portable_layout {
        layout.validate(&m.id)?;
    }
    for rel in &m.preserve_paths {
        if !is_safe_relative_path(rel) {
            bail!("{}: preservePaths has unsafe path {rel:?}", m.id);
        }
    }
    Ok(())
}

fn check_args(args: &[Arg], ids: &[&str], engine: &str) -> Result<()> {
    for arg in args {
        match arg {
            Arg::Plain(_) => {}
            Arg::When { when: id, args } | Arg::Unless { unless: id, args } => {
                if !ids.contains(&id.as_str()) {
                    bail!("{engine}: launch template uses unknown option {id}");
                }
                check_args(args, ids, engine)?;
            }
        }
    }
    Ok(())
}

fn validate_source(source: &Source, engine_id: &str) -> Result<()> {
    match source {
        Source::Github {
            repo,
            assets,
            tag_pattern,
            checksums,
            extra_assets,
            ..
        } => {
            validate_repo_slug(repo, "github.repo", engine_id)?;
            for pattern in assets
                .values()
                .chain(extra_assets.values().flatten())
                .chain(tag_pattern.iter())
                .chain(checksums.iter())
            {
                regex::Regex::new(pattern)
                    .with_context(|| format!("{engine_id}: bad pattern {pattern}"))?;
            }
        }
        Source::Gitlab {
            host,
            project,
            assets,
            tag_pattern,
            checksums,
            ..
        } => {
            normalize_https_host(host)
                .with_context(|| format!("{engine_id}: invalid gitlab.host"))?;
            validate_repo_slug(project, "gitlab.project", engine_id)?;
            for pattern in assets
                .values()
                .chain(tag_pattern.iter())
                .chain(checksums.iter())
            {
                regex::Regex::new(pattern)
                    .with_context(|| format!("{engine_id}: bad pattern {pattern}"))?;
            }
        }
        Source::Forgejo {
            host,
            repo,
            assets,
            tag_pattern,
            checksums,
            ..
        } => {
            normalize_https_host(host)
                .with_context(|| format!("{engine_id}: invalid forgejo.host"))?;
            validate_repo_slug(repo, "forgejo.repo", engine_id)?;
            for pattern in assets
                .values()
                .chain(tag_pattern.iter())
                .chain(checksums.iter())
            {
                regex::Regex::new(pattern)
                    .with_context(|| format!("{engine_id}: bad pattern {pattern}"))?;
            }
        }
        Source::Buildbot {
            index,
            version_pattern,
            ..
        } => {
            validate_https_url(index, "buildbot.index", engine_id)?;
            regex::Regex::new(version_pattern)
                .with_context(|| format!("{engine_id}: bad pattern {version_pattern}"))?;
        }
        Source::Page { url, base, assets } => {
            validate_https_url(url, "page.url", engine_id)?;
            if let Some(base) = base.as_deref() {
                validate_https_url(base, "page.base", engine_id)?;
            }
            for pattern in assets.values() {
                regex::Regex::new(pattern)
                    .with_context(|| format!("{engine_id}: bad pattern {pattern}"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_bios_layout(m: &EngineManifest) -> Result<()> {
    for (sys, sub) in &m.bios_layout.system_subdirs {
        if !sub.is_empty() && !is_safe_relative_path(sub) {
            bail!(
                "{}: biosLayout.systemSubdirs[{sys:?}] has unsafe path {sub:?}",
                m.id
            );
        }
    }
    for (src, dst) in &m.bios_layout.file_names {
        if !is_safe_relative_path(dst) {
            bail!(
                "{}: biosLayout.fileNames[{src:?}] has unsafe path {dst:?}",
                m.id
            );
        }
    }
    for (sys, spec) in &m.bios_layout.system_bios {
        for file in &spec.files {
            if file.pattern.is_none() && !is_safe_relative_path(&file.name) {
                bail!(
                    "{}: biosLayout.systemBios[{sys:?}] file {:?} has unsafe name",
                    m.id,
                    file.name
                );
            }
            if let Some(sub) = file.subdir.as_deref()
                && !sub.is_empty()
                && !is_safe_relative_path(sub)
            {
                bail!(
                    "{}: biosLayout.systemBios[{sys:?}] file {:?} has unsafe subdir {sub:?}",
                    m.id,
                    file.name
                );
            }
            if let Some(pattern) = file.pattern.as_deref() {
                regex::Regex::new(pattern).with_context(|| {
                    format!(
                        "{}: biosLayout.systemBios[{sys:?}] bad pattern {pattern}",
                        m.id
                    )
                })?;
            }
        }
    }
    Ok(())
}
