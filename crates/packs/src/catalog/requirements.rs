//! Explicit version requirements from reviewed visual packages. Earlier
//! signed catalogs also have human-readable notes in these fields. A note
//! does not name a resource to open, fetch, install or grant access to.
use super::{AddonKind, CatalogPackEntry};
use crate::{PacksService, is_valid_hub_pack_id};
use anyhow::{Context as _, Result, ensure};
use semver::{Version, VersionReq};
use std::collections::BTreeSet;

pub(crate) fn dependency<'a>(
    id: &str,
    spec: &'a str,
    seen: &mut BTreeSet<&'a str>,
) -> Result<(&'a str, VersionReq)> {
    let (name, req) = spec
        .split_once('@')
        .context("dependencies: use community.name@^1.0.0")?;
    ensure!(
        is_valid_hub_pack_id(name) && name != id && seen.insert(name),
        "dependencies: invalid, repeated or self reference {name:?}"
    );
    Ok((
        name,
        VersionReq::parse(req).context("dependencies: invalid version requirement")?,
    ))
}

fn compatible(requirement: &str) -> Result<()> {
    compatible_with(requirement, &Version::parse(env!("CARGO_PKG_VERSION"))?)
}

pub(super) fn compatible_with(requirement: &str, current: &Version) -> Result<()> {
    let text = requirement.trim();
    if text.is_empty() || text.starts_with(char::is_alphabetic) {
        // Original labels such as "Irori 1.6.8 · API 1".
        return Ok(());
    }
    let range =
        VersionReq::parse(text).context("compatibility: invalid Irori version requirement")?;
    ensure!(
        range.matches(current),
        "compatibility: Irori {current} does not satisfy {text}"
    );
    Ok(())
}

impl PacksService {
    /// Check signed visual requirements before downloading, previewing or
    /// committing. Callers still have to verify the envelope and package.
    pub fn check_pack_requirements(&self, entry: &CatalogPackEntry) -> Result<()> {
        ensure!(entry.kind == AddonKind::Pack, "expected a visual package");
        let Some(details) = &entry.details else {
            return Ok(());
        };
        ensure!(details.is_valid(), "invalid release details");
        compatible(&details.compatibility)?;
        let mut seen = BTreeSet::new();
        for spec in &details.dependencies {
            if !spec.contains('@') {
                continue;
            }
            let (id, range) = dependency(&entry.id, spec, &mut seen)?;
            let installed = self
                .get_installed(id)
                .filter(|p| p.manifest.id == id)
                .with_context(|| format!("dependencies: missing {spec}"))?;
            let version = Version::parse(&installed.manifest.version)?;
            ensure!(
                range.matches(&version),
                "dependencies: installed {id}@{version} does not satisfy {range}"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatibility_uses_host_version_and_preserves_legacy_notes() {
        for note in [
            "",
            "Irori 1.6.8 · API 1",
            ">=0.1.0",
            env!("CARGO_PKG_VERSION"),
        ] {
            compatible(note).unwrap();
        }
        for invalid in [">=9999", "<0.1.0", ">=", "1.x.y.z"] {
            assert!(compatible(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn only_distinct_hub_ids_can_name_an_installation() {
        let mut seen = BTreeSet::new();
        let mut check = |spec| dependency("community.one", spec, &mut seen);
        assert!(
            check("community.two@^1.0.0")
                .unwrap()
                .1
                .matches(&Version::new(1, 1, 0))
        );
        for invalid in [
            "community.two@*",
            "community.one@*",
            "../somewhere@*",
            "community.three@bad",
            "community.four",
        ] {
            assert!(check(invalid).is_err(), "{invalid}");
        }
    }
}
