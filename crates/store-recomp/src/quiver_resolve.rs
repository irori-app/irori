//! Quiver verified release resolution, unified multi-source release resolver,
//! and build option enumeration for `RecompStore`.

use anyhow::{Result, bail};
use irori_core::InstallPlatform;
use irori_core_io::github_releases::CheckKind;
use irori_recomp_api::{
    Arch, AssetKind, CatalogEntry, CatalogSource, Os, ReleaseAsset, classify_asset, pick_asset,
};

use crate::catalog::{self, CachedAsset, ParsedRelease};
use crate::records::Layout;
use crate::{RecompStore, os_of};

/// Resolved downloadable release asset together with its originating catalog feed.
pub(crate) struct ResolvedRelease {
    pub(crate) entry: CatalogEntry,
    pub(crate) release: ParsedRelease,
    pub(crate) asset: ReleaseAsset,
    pub(crate) kind: AssetKind,
    pub(crate) source: CatalogSource,
    pub(crate) listed_version: Option<String>,
}

/// Collect preferred executable filename hints from `boot.start` and Quiver's
/// `preferredExecutables` for `platform`.
pub(crate) fn preferred_exe_hints(entry: &CatalogEntry, platform: InstallPlatform) -> Vec<String> {
    let mut hints = Vec::new();
    if let Some(start) = entry.boot.as_ref().and_then(|b| b.start.clone())
        && !start.trim().is_empty()
    {
        hints.push(start);
    }
    if let Some(q) = &entry.quiver {
        if let Ok(os) = os_of(platform)
            && let Some(os_hints) = q.preferred_executables.get(os.catalog_key())
        {
            for h in os_hints {
                if !h.trim().is_empty() && !hints.contains(h) {
                    hints.push(h.clone());
                }
            }
        }
        for names in q.preferred_executables.values() {
            for h in names {
                if !h.trim().is_empty() && !hints.contains(h) {
                    hints.push(h.clone());
                }
            }
        }
    }
    hints
}

impl RecompStore {
    pub(crate) async fn resolve_release_for(
        &self,
        app: &str,
        platform: InstallPlatform,
        check: CheckKind,
        preferred_source: Option<CatalogSource>,
    ) -> Result<ResolvedRelease> {
        let os = os_of(platform)?;
        let entry = self.resolve_entry(app).await?;
        let configured_rl_url = (self.settings)().recomps_catalog_url.clone();
        let boot_kind = entry.boot.as_ref().map(|b| b.kind);
        let wants_quiver_first = preferred_source == Some(CatalogSource::Quiver)
            || (preferred_source.is_none()
                && !entry
                    .effective_sources()
                    .contains(&CatalogSource::RecompLauncher));

        if wants_quiver_first
            && let Some((release, asset, kind, listed_version)) =
                resolve_quiver_release(&self.layout, &configured_rl_url, &entry, os, check).await
        {
            return Ok(ResolvedRelease {
                entry,
                release,
                asset,
                kind,
                source: CatalogSource::Quiver,
                listed_version,
            });
        }

        if entry.forgejo_repo().is_some()
            && let Some((release, asset, kind)) =
                catalog::resolve_direct_catalog_asset(&self.layout, &entry, os, boot_kind).await
        {
            return Ok(ResolvedRelease {
                entry,
                release,
                asset,
                kind,
                source: CatalogSource::RecompLauncher,
                listed_version: None,
            });
        }

        if let Some((owner, repo)) = entry.github_repo() {
            if let Some((release, asset, kind)) =
                catalog::resolve_direct_catalog_asset(&self.layout, &entry, os, boot_kind).await
            {
                return Ok(ResolvedRelease {
                    entry,
                    release,
                    asset,
                    kind,
                    source: CatalogSource::RecompLauncher,
                    listed_version: None,
                });
            }
            let rl_blocked = entry
                .files
                .get(os.catalog_key())
                .is_some_and(|f| f.is_blocked_unverified());
            if rl_blocked
                && let Some((release, asset, kind, listed_version)) =
                    resolve_quiver_release(&self.layout, &configured_rl_url, &entry, os, check)
                        .await
            {
                return Ok(ResolvedRelease {
                    entry,
                    release,
                    asset,
                    kind,
                    source: CatalogSource::Quiver,
                    listed_version,
                });
            }
            if let Some((release, asset, kind)) =
                catalog::resolve_web_release(&self.layout, &entry, os, boot_kind, check).await
            {
                return Ok(ResolvedRelease {
                    entry,
                    release,
                    asset,
                    kind,
                    source: CatalogSource::RecompLauncher,
                    listed_version: None,
                });
            }
            if let Some((release, asset, kind)) =
                catalog::resolve_direct_assets_entry(&self.layout, &entry, os, boot_kind).await
            {
                return Ok(ResolvedRelease {
                    entry,
                    release,
                    asset,
                    kind,
                    source: CatalogSource::RecompLauncher,
                    listed_version: None,
                });
            }
            match catalog::fetch_latest_release(&self.layout, owner, repo, check).await {
                Ok(release) => {
                    let assets = release.release_assets();
                    let pattern = entry.assets.get(os.catalog_key()).map(String::as_str);
                    if let Some(picked) =
                        pick_asset(&assets, pattern, os, Arch::current(), boot_kind)
                    {
                        return Ok(ResolvedRelease {
                            entry,
                            release,
                            asset: picked.asset.clone(),
                            kind: picked.kind,
                            source: CatalogSource::RecompLauncher,
                            listed_version: None,
                        });
                    }
                }
                Err(e) => {
                    if !wants_quiver_first
                        && let Some((release, asset, kind, listed_version)) =
                            resolve_quiver_release(
                                &self.layout,
                                &configured_rl_url,
                                &entry,
                                os,
                                check,
                            )
                            .await
                    {
                        return Ok(ResolvedRelease {
                            entry,
                            release,
                            asset,
                            kind,
                            source: CatalogSource::Quiver,
                            listed_version,
                        });
                    }
                    return Err(e);
                }
            }
        }

        if !wants_quiver_first
            && let Some((release, asset, kind, listed_version)) =
                resolve_quiver_release(&self.layout, &configured_rl_url, &entry, os, check).await
        {
            return Ok(ResolvedRelease {
                entry,
                release,
                asset,
                kind,
                source: CatalogSource::Quiver,
                listed_version,
            });
        }

        bail!("No {} build was found for {}", platform.label(), entry.name)
    }

    pub(crate) async fn check_updatable_games(&self) -> Result<Vec<String>> {
        let installed: Vec<(String, crate::records::InstalledRecord)> = {
            let s = self.state.read();
            s.installed
                .iter()
                .filter(|(_, r)| {
                    r.installed && !r.pinned_version && (!r.tag.is_empty() || !r.version.is_empty())
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        if installed.is_empty() {
            return Ok(Vec::new());
        }
        let configured = (self.settings)().recomps_catalog_url.clone();
        let rl_url = catalog::catalog_url(&self.layout, &configured);
        let t_url = catalog::trending_url(&self.layout, &configured);
        let q_url = catalog::quiver_api_url(&self.layout, &configured);
        let catalog = match catalog::fetch_or_cached_merged(
            &self.layout,
            &rl_url,
            t_url.as_deref(),
            q_url.as_deref(),
            false,
        )
        .await
        {
            Ok(loaded) => {
                let mut s = self.state.write();
                s.warnings = loaded.warnings;
                if s.catalog.is_some() {
                    s.catalog = Some(loaded.catalog.clone());
                    s.trending = loaded.trending;
                    s.recompose();
                }
                Some(loaded.catalog)
            }
            Err(e) => {
                tracing::debug!("refreshing Recomp catalog for update check: {e:#}");
                self.state.read().catalog.clone()
            }
        };
        let mut updatable = Vec::new();
        for (app, rec) in installed {
            if rec.version == "imported" || rec.version == "offline" {
                continue;
            }
            if let Some(entry) = catalog.as_ref().and_then(|c| c.find(&app)) {
                if rec.effective_source() == CatalogSource::Quiver {
                    if let Some(q_ver) = entry
                        .quiver
                        .as_ref()
                        .filter(|q| q.pinned)
                        .and_then(|q| q.version.as_deref())
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        && q_ver != rec.version
                        && rec.listed_version.as_deref() != Some(q_ver)
                    {
                        updatable.push(app);
                    }
                    continue;
                }
                if let Ok(os) = os_of(rec.platform) {
                    let os_tag = entry.tag_for_os(os);
                    let digest = entry.files.get(os.catalog_key());
                    let tag_changed = os_tag.is_some_and(|t| !rec.tag.is_empty() && t != rec.tag);
                    let rebuilt_same_tag = digest.is_some_and(|d| {
                        !d.is_blocked_unverified()
                            && d.sha256
                                .as_deref()
                                .map(str::trim)
                                .filter(|h| h.len() == 64)
                                .is_some_and(|h| {
                                    rec.sha256.as_deref().is_some_and(|cur| {
                                        !cur.is_empty() && !cur.eq_ignore_ascii_case(h)
                                    })
                                })
                    });
                    if tag_changed || rebuilt_same_tag {
                        updatable.push(app);
                        continue;
                    }
                    if os_tag.is_some() {
                        continue;
                    }
                }
            }
            let Some(raw_repo) = rec.repo.as_deref() else {
                continue;
            };
            let Some((owner, repo)) = raw_repo.split_once('/') else {
                continue;
            };
            match catalog::fetch_latest_release(&self.layout, owner, repo, CheckKind::Automatic)
                .await
            {
                Ok(rel) if !rel.tag_name.is_empty() && rel.tag_name != rec.tag => {
                    updatable.push(app);
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::debug!("update check for recomp {app}: {e:#}");
                }
            }
        }
        Ok(updatable)
    }
}

/// Selectable build option exposed for a catalog entry on the host OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogBuildOption {
    pub source: CatalogSource,
    pub platform: InstallPlatform,
    pub version: String,
    pub verified: bool,
}

/// Enumerate installable `(source, platform)` build options for `entry`.
pub fn build_options_for(entry: &CatalogEntry) -> Vec<CatalogBuildOption> {
    let mut out = Vec::new();
    let sources = entry.effective_sources();
    let platforms = [
        ("linux", Os::Linux, InstallPlatform::Linux),
        ("macos", Os::Mac, InstallPlatform::Mac),
        ("windows", Os::Windows, InstallPlatform::Windows),
    ];

    let is_forgejo = entry.forgejo_repo().is_some();
    if sources.contains(&CatalogSource::RecompLauncher)
        && (entry.github_repo().is_some() || is_forgejo)
    {
        for &(sys, os, platform) in &platforms {
            let file_digest = entry.files.get(sys);
            if file_digest.is_some_and(|d| d.is_blocked_unverified()) {
                continue;
            }
            if is_forgejo {
                let has_sha_file = file_digest.is_some_and(|d| {
                    d.name.as_deref().is_some_and(|n| !n.trim().is_empty())
                        && d.sha256.as_deref().map(str::trim).is_some_and(|h| {
                            h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                });
                if !has_sha_file {
                    continue;
                }
            }
            let has_sys = entry.systems.iter().any(|s| s.eq_ignore_ascii_case(sys))
                || entry.assets.keys().any(|k| k.eq_ignore_ascii_case(sys))
                || file_digest.is_some();
            if !has_sys {
                continue;
            }
            let version = entry
                .tag_for_os(os)
                .or(entry.version.as_deref())
                .unwrap_or_default()
                .to_owned();
            let verified = file_digest.is_some_and(|d| d.is_verified());
            out.push(CatalogBuildOption {
                source: CatalogSource::RecompLauncher,
                platform,
                version,
                verified,
            });
        }
    }

    if let Some(quiver) = &entry.quiver {
        for &(sys, _, platform) in &platforms {
            if !quiver.has_installable_build(sys) {
                continue;
            }
            out.push(CatalogBuildOption {
                source: CatalogSource::Quiver,
                platform,
                version: quiver.version.clone().unwrap_or_default(),
                verified: true,
            });
        }
    }

    out
}

/// Resolve a verified release asset from Quiver's public API for `entry` and `os`.
pub async fn resolve_quiver_release(
    layout: &Layout,
    configured_rl_url: &str,
    entry: &CatalogEntry,
    os: Os,
    check: CheckKind,
) -> Option<(ParsedRelease, ReleaseAsset, AssetKind, Option<String>)> {
    let quiver = entry.quiver.as_ref()?;
    if !quiver.pinned || quiver.slug.trim().is_empty() {
        return None;
    }
    let base_url = catalog::quiver_api_url(layout, configured_rl_url)?;
    let rel = catalog::fetch_quiver_release_cached(layout, &base_url, &quiver.slug, check)
        .await
        .ok()??;
    if rel.assets.is_empty() {
        return None;
    }

    let os_key = os.catalog_key();
    let preferred: Vec<&str> = quiver
        .preferred_executables
        .get(os_key)
        .map(|v| v.iter().map(String::as_str).collect())
        .unwrap_or_default();
    let arch = Arch::current();

    let candidates: Vec<ReleaseAsset> = rel
        .assets
        .iter()
        .filter(|a| a.os.is_none_or(|a_os| a_os == os))
        .filter(|a| arch_compatible(&a.architecture, arch))
        .map(|a| a.asset.clone())
        .collect();

    if candidates.is_empty() {
        return None;
    }

    // Prefer explicit pattern matches from Quiver's `preferredExecutables`, then `pick_asset`.
    let boot_kind = entry.boot.as_ref().map(|b| b.kind);
    let mut chosen = None;
    for pat in &preferred {
        if let Some(p) = pick_asset(&candidates, Some(pat), os, arch, boot_kind) {
            chosen = Some((p.asset.clone(), p.kind));
            break;
        }
    }
    let (asset, kind) = chosen.or_else(|| {
        pick_asset(&candidates, None, os, arch, boot_kind)
            .map(|p| (p.asset.clone(), p.kind))
            .or_else(|| {
                candidates.into_iter().find_map(|a| {
                    let k = classify_asset(&a.name, boot_kind);
                    (k != AssetKind::Unsupported).then_some((a, k))
                })
            })
    })?;

    let tag = if rel.version.is_empty() {
        quiver.version.clone().unwrap_or_default()
    } else {
        rel.version.clone()
    };
    let listed = quiver.version.clone().filter(|v| v != &tag);
    let parsed = ParsedRelease {
        tag_name: tag,
        name: None,
        html_url: entry
            .page_url_for(CatalogSource::Quiver)
            .or_else(|| entry.repo_url()),
        body: None,
        prerelease: false,
        assets: vec![CachedAsset {
            name: asset.name.clone(),
            browser_download_url: asset.download_url.clone(),
            size: asset.size,
            sha256: asset.sha256.clone(),
        }],
    };
    Some((parsed, asset, kind, listed))
}

fn arch_compatible(arch_str: &str, host: Arch) -> bool {
    match arch_str {
        "" | "unknown" | "universal" => true,
        "x64" | "x86_64" | "amd64" => matches!(host, Arch::X64) || cfg!(target_os = "macos"),
        "x86" | "i386" | "i686" => matches!(host, Arch::X64),
        "arm64" | "aarch64" => matches!(host, Arch::Arm64),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::arch_compatible;
    use irori_recomp_api::Arch;

    #[test]
    fn arch_compatible_matches_host_architectures() {
        for host in [Arch::X64, Arch::Arm64] {
            assert!(arch_compatible("", host));
            assert!(arch_compatible("unknown", host));
            assert!(arch_compatible("universal", host));
            assert!(!arch_compatible("mips", host));
        }
        assert!(arch_compatible("x64", Arch::X64));
        assert!(arch_compatible("x86_64", Arch::X64));
        assert!(arch_compatible("x86", Arch::X64));
        assert!(!arch_compatible("arm64", Arch::X64));

        assert!(arch_compatible("arm64", Arch::Arm64));
        assert!(arch_compatible("aarch64", Arch::Arm64));
        assert!(!arch_compatible("x86", Arch::Arm64));
        assert_eq!(
            arch_compatible("x64", Arch::Arm64),
            cfg!(target_os = "macos")
        );
    }
}
