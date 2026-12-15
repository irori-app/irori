//! On-demand Mod Detail fetching, folder lookup, and specific-version installs
//! for `Stores > Mods` (`Backend::mod_store_detail`, `mod_folder_path`,
//! `install_store_mod_version`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result, bail};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_mods::gamebanana;
use irori_mods::nexus::{self, ApiKey, NxmLink};
use irori_mods::thunderstore::{self, Community, SearchPage};
use irori_mods::{
    ModDependencyRef, ModEntry, ModLibrary, ModList, ModSort, ModSource, ModVersionEntry,
    RichBodyFormat, StoreModAction, StoreModCard, StoreModDetail, layout,
};

use crate::Backend;
use crate::mod_store::StoreInstallOutcome;
use crate::mods::{InstallOutcome, ModProgress, SavedNexus, lock_for, new_entry, nexus_key_file};

fn is_loader_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("bepinexpack") || lower == "melonloader"
}

fn find_installed_ts_version(list: &ModList, namespace: &str, name: &str) -> Option<String> {
    let key = format!("ts:{namespace}-{name}").to_ascii_lowercase();
    list.mods.iter().find_map(|m| {
        if m.source.key().as_deref() == Some(key.as_str()) {
            Some(m.version.clone().unwrap_or_default())
        } else {
            None
        }
    })
}

fn find_installed_nexus_version(list: &ModList, domain: &str, mod_id: u64) -> Option<String> {
    let key = format!("nexus:{domain}:{mod_id}");
    list.mods.iter().find_map(|m| {
        if m.source.key().as_deref() == Some(key.as_str()) {
            Some(m.version.clone().unwrap_or_default())
        } else {
            None
        }
    })
}

fn format_unix_date(ts: i64) -> Option<String> {
    if ts <= 0 {
        return None;
    }
    let z = ts.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    Some(format!("{year:04}-{m:02}-{d:02}"))
}

impl Backend {
    pub async fn search_thunderstore_sorted(
        &self,
        community: &str,
        query: &str,
        sort: ModSort,
        page: u32,
    ) -> Result<SearchPage> {
        thunderstore::search_sorted(thunderstore::BASE, community, query, sort, page).await
    }

    pub(crate) async fn nexus_api_key_opt(&self) -> Option<ApiKey> {
        let path = nexus_key_file();
        self.spawn_blocking(move || irori_secrets::load::<SavedNexus>(&path).map(|s| s.key))
            .await
            .ok()
            .flatten()
    }

    pub(crate) async fn install_thunderstore_with_override(
        &self,
        id: &GameId,
        community: &Community,
        namespace: &str,
        name: &str,
        version_override: Option<(String, String)>,
        progress: ModProgress,
    ) -> Result<Vec<String>> {
        if !community.supported() {
            bail!(
                "Irori can't install mods for {} yet (it uses the {} loader)",
                community.name,
                community.loader
            );
        }
        let (_, game_dir) = self.mod_game_idle(id)?;
        let eco = self.thunderstore_ecosystem().await?;
        let lib = ModLibrary::for_game(id);
        let list = lib.load()?;
        let wanted = format!("{namespace}-{name}").to_lowercase();
        let installed: HashSet<String> = list
            .mods
            .iter()
            .filter_map(|m| match &m.source {
                ModSource::Thunderstore {
                    namespace, name, ..
                } => Some(format!("{namespace}-{name}").to_lowercase()),
                _ => None,
            })
            .filter(|key| *key != wanted)
            .collect();
        let mut packages =
            thunderstore::resolve(thunderstore::BASE, namespace, name, &installed).await?;
        if let Some((ver, url)) = version_override
            && let Some(target) = packages
                .iter_mut()
                .find(|p| p.full_name().eq_ignore_ascii_case(&wanted))
        {
            target.version = ver;
            target.download_url = url;
        }
        let mut done = Vec::new();
        for package in packages {
            let full = package.full_name();
            let staging = lib.staging()?;
            let archive = staging.path().join("package.zip");
            progress.done.store(0, Ordering::Relaxed);
            progress.total.store(0, Ordering::Relaxed);
            irori_mods::download_to(
                &package.download_url,
                &archive,
                irori_mods::MAX_MOD_BYTES,
                Some(progress.clone()),
                &CancellationToken::new(),
            )
            .await
            .with_context(|| format!("downloading {full}"))?;
            let unpacked = staging.path().join("unpacked");
            irori_mods::archive::extract(&archive, &unpacked, &CancellationToken::new()).await?;
            let lock = lock_for(id);
            let _guard = lock.lock().await;
            let (lib2, community, eco, game_dir) = (
                lib.clone(),
                community.clone(),
                eco.clone(),
                game_dir.clone(),
            );
            let app = self.settings.app();
            let tree = staging.path().join("tree");
            let entry = new_entry(
                package.name.replace('_', " "),
                Some(package.version.clone()),
                ModSource::Thunderstore {
                    community: community.id.clone(),
                    namespace: package.namespace.clone(),
                    name: package.name.clone(),
                },
            );
            let entry = ModEntry {
                author: Some(package.namespace.clone()),
                summary: (!package.description.is_empty()).then(|| package.description.clone()),
                dependencies: package
                    .dependencies
                    .iter()
                    .filter_map(|d| thunderstore::split_dependency(d))
                    .map(|(ns, n)| format!("{ns}-{n}"))
                    .collect(),
                ..entry
            };
            self.spawn_blocking(move || -> Result<()> {
                let loader = eco.loader_package(&community, &full);
                let icon = unpacked.join("icon.png");
                layout::import(&unpacked, &tree, &game_dir, |rel| {
                    thunderstore::route(&community, loader, &full, rel)
                })?;
                let mut list = lib2.load()?;
                let replaces = list.find_source(&entry.source).map(|m| m.id.clone());
                let new = lib2.add(&mut list, &tree, entry, replaces.as_deref(), &app)?;
                if icon.is_file() {
                    let _ = std::fs::copy(&icon, lib2.mod_dir(&new)?.join("icon.png"));
                }
                Ok(())
            })
            .await??;
            done.push(package.name.replace('_', " "));
            self.mods_changed(id);
        }
        Ok(done)
    }

    /// Local folder on disk for an installed mod (`<data>/mods/<runner>/<app>/<mod_id>`).
    pub fn mod_folder_path(&self, id: &GameId, mod_id: &str) -> Result<PathBuf> {
        ModLibrary::for_game(id).mod_dir(mod_id)
    }

    /// Fetch full on-demand details for a mod card (README/description, versions,
    /// gallery, dependencies crossed against installed mods, and metadata).
    pub async fn mod_store_detail(
        &self,
        id: &GameId,
        card: &StoreModCard,
    ) -> Result<StoreModDetail> {
        let list = ModLibrary::for_game(id).load().unwrap_or_default();
        match &card.action {
            StoreModAction::DirectThunderstore {
                community,
                namespace,
                name,
                ..
            } => {
                let detail = thunderstore::package_detail(
                    thunderstore::BASE,
                    Some(community.as_str()),
                    namespace,
                    name,
                )
                .await?;
                let dependencies = detail
                    .dependencies
                    .iter()
                    .filter_map(|raw| {
                        let (ns, pkg_name) = thunderstore::split_dependency(raw)?;
                        let version_req = raw.rsplit_once('-').map(|(_, v)| v.to_string());
                        let installed_version = find_installed_ts_version(&list, &ns, &pkg_name);
                        let display = pkg_name.replace('_', " ");
                        let is_loader = is_loader_name(&pkg_name);
                        let action = installed_version.is_none().then(|| {
                            StoreModAction::DirectThunderstore {
                                community: community.clone(),
                                namespace: ns.clone(),
                                name: pkg_name.clone(),
                                version: String::new(),
                                dep_count: 0,
                            }
                        });
                        Some(ModDependencyRef {
                            name: display,
                            author: Some(ns),
                            version_req,
                            is_loader,
                            installed_version,
                            action,
                        })
                    })
                    .collect();
                let versions = detail
                    .versions
                    .into_iter()
                    .map(|v| ModVersionEntry {
                        version: v.version,
                        file_name: None,
                        file_id: None,
                        size_bytes: (v.file_size > 0).then_some(v.file_size),
                        published_at: v.date_created,
                        notes: None,
                        download_url: Some(v.download_url),
                        category: None,
                    })
                    .collect();
                let body = detail
                    .readme_markdown
                    .unwrap_or_else(|| detail.description.clone());
                let categories = if detail.categories.is_empty() {
                    card.categories.clone()
                } else {
                    detail.categories
                };
                Ok(StoreModDetail {
                    body,
                    body_format: RichBodyFormat::Markdown,
                    gallery_urls: Vec::new(),
                    categories,
                    dependencies,
                    versions,
                    changelog: detail.changelog_markdown,
                    license: None,
                    source_url: detail.website_url,
                    page_url: card.page_url.clone(),
                    published_at: detail.date_created,
                    updated_at: detail.date_updated,
                    size_bytes: (detail.file_size > 0).then_some(detail.file_size),
                    package_id: Some(format!("{}-{}", detail.namespace, detail.name)),
                    nexus_auth_required_for_files: false,
                })
            }
            StoreModAction::DirectGameBanana {
                game_id, mod_id, ..
            } => {
                let detail = gamebanana::mod_details(gamebanana::API_BASE, *mod_id).await?;
                let dependencies = detail
                    .requirements
                    .into_iter()
                    .map(|r| ModDependencyRef {
                        name: r.name,
                        author: None,
                        version_req: None,
                        is_loader: false,
                        installed_version: None,
                        action: None,
                    })
                    .collect();
                let primary_size = detail.files.first().map(|f| f.size).filter(|&s| s > 0);
                let versions = detail
                    .files
                    .into_iter()
                    .map(|f| ModVersionEntry {
                        version: detail
                            .version
                            .clone()
                            .unwrap_or_else(|| f.file_name.clone()),
                        file_name: Some(f.file_name),
                        file_id: Some(f.id),
                        size_bytes: (f.size > 0).then_some(f.size),
                        published_at: detail.updated_at.clone(),
                        notes: f.description,
                        download_url: Some(f.download_url),
                        category: None,
                    })
                    .collect();
                let mut categories = card.categories.clone();
                if let Some(cat) = detail.category
                    && !categories.iter().any(|c| c.eq_ignore_ascii_case(&cat))
                {
                    categories.push(cat);
                }
                Ok(StoreModDetail {
                    body: if detail.body_html.is_empty() {
                        card.summary.clone()
                    } else {
                        detail.body_html
                    },
                    body_format: RichBodyFormat::Html,
                    gallery_urls: detail.gallery_urls,
                    categories,
                    dependencies,
                    versions,
                    changelog: None,
                    license: detail.license,
                    source_url: None,
                    page_url: Some(detail.page_url),
                    published_at: detail.published_at,
                    updated_at: detail.updated_at,
                    size_bytes: primary_size,
                    package_id: Some(format!("gb:{game_id}:{mod_id}")),
                    nexus_auth_required_for_files: false,
                })
            }
            StoreModAction::DirectNexus { domain, mod_id, .. }
            | StoreModAction::NexusBrowser { domain, mod_id, .. } => {
                let api_key = self.nexus_api_key_opt().await;
                let client = api_key.clone().map(nexus::Client::new);
                let gql_fut =
                    nexus::fetch_detail_graphql(nexus::API, api_key.as_ref(), domain, *mod_id);
                let (gql_res, files_res, changelogs_res) = match &client {
                    Some(c) => {
                        let (g, f, cl) = tokio::join!(
                            gql_fut,
                            c.files(domain, *mod_id),
                            c.changelogs(domain, *mod_id),
                        );
                        (g, Some(f), Some(cl))
                    }
                    None => (gql_fut.await, None, None),
                };
                let gql = gql_res.unwrap_or_default();
                let changelogs = changelogs_res.and_then(Result::ok).unwrap_or_default();
                let mut versions = Vec::new();
                let mut primary_size = None;
                if let Some(Ok(files)) = files_res {
                    for f in files.into_iter().filter(|f| f.is_current()).take(25) {
                        if primary_size.is_none() && f.size_bytes > 0 {
                            primary_size = Some(f.size_bytes);
                        }
                        let notes = changelogs.get(&f.version).map(|lines| lines.join("\n"));
                        versions.push(ModVersionEntry {
                            version: if f.version.is_empty() {
                                f.name.clone()
                            } else {
                                f.version
                            },
                            file_name: Some(f.file_name),
                            file_id: Some(f.file_id),
                            size_bytes: (f.size_bytes > 0).then_some(f.size_bytes),
                            published_at: format_unix_date(f.uploaded),
                            notes,
                            download_url: None,
                            category: (!f.category.is_empty()).then_some(f.category),
                        });
                    }
                }
                let changelog_text = (!changelogs.is_empty()).then(|| {
                    let mut out = String::new();
                    for (ver, lines) in changelogs.iter().rev().take(12) {
                        out.push_str(&format!("### {ver}\n"));
                        for line in lines {
                            out.push_str(&format!("- {line}\n"));
                        }
                        out.push('\n');
                    }
                    out
                });
                let dependencies = gql
                    .requirements
                    .into_iter()
                    .map(|r| {
                        let installed_version = r
                            .mod_id
                            .and_then(|mid| find_installed_nexus_version(&list, domain, mid));
                        ModDependencyRef {
                            name: r.name,
                            author: None,
                            version_req: r.notes,
                            is_loader: false,
                            installed_version,
                            action: None,
                        }
                    })
                    .collect();
                let mut categories = card.categories.clone();
                if let Some(cat) = gql.category
                    && !categories.iter().any(|c| c.eq_ignore_ascii_case(&cat))
                {
                    categories.push(cat);
                }
                let body = if !gql.description_bbcode.is_empty() {
                    gql.description_bbcode
                } else if !gql.summary.is_empty() {
                    gql.summary
                } else {
                    card.summary.clone()
                };
                Ok(StoreModDetail {
                    body,
                    body_format: RichBodyFormat::BbCode,
                    gallery_urls: Vec::new(),
                    categories,
                    dependencies,
                    versions,
                    changelog: changelog_text,
                    license: None,
                    source_url: None,
                    page_url: card.page_url.clone(),
                    published_at: gql.created_at,
                    updated_at: gql.updated_at,
                    size_bytes: primary_size,
                    package_id: Some(format!("nexus:{domain}:{mod_id}")),
                    nexus_auth_required_for_files: client.is_none(),
                })
            }
            StoreModAction::SteamWorkshopSubscribe {
                app_id,
                published_file_id,
            } => Ok(StoreModDetail {
                body: card.summary.clone(),
                body_format: RichBodyFormat::BbCode,
                gallery_urls: Vec::new(),
                categories: card.categories.clone(),
                dependencies: Vec::new(),
                versions: Vec::new(),
                changelog: None,
                license: None,
                source_url: None,
                page_url: card.page_url.clone(),
                published_at: None,
                updated_at: card.updated_at.clone(),
                size_bytes: None,
                package_id: Some(format!("workshop:{app_id}:{published_file_id}")),
                nexus_auth_required_for_files: false,
            }),
        }
    }

    /// Install a specific version or file chosen on the Mod Detail page.
    pub async fn install_store_mod_version(
        &self,
        id: &GameId,
        card: &StoreModCard,
        entry: &ModVersionEntry,
        progress: ModProgress,
    ) -> Result<StoreInstallOutcome> {
        match &card.action {
            StoreModAction::DirectThunderstore {
                community,
                namespace,
                name,
                ..
            } => {
                let eco = self.thunderstore_ecosystem().await?;
                let comm = eco
                    .communities
                    .iter()
                    .find(|c| c.id.eq_ignore_ascii_case(community))
                    .cloned()
                    .with_context(|| format!("unknown Thunderstore community '{community}'"))?;
                let version_override = entry
                    .download_url
                    .as_ref()
                    .map(|url| (entry.version.clone(), url.clone()));
                let names = self
                    .install_thunderstore_with_override(
                        id,
                        &comm,
                        namespace,
                        name,
                        version_override,
                        progress,
                    )
                    .await?;
                Ok(StoreInstallOutcome::Installed { names })
            }
            StoreModAction::DirectGameBanana {
                game_id, mod_id, ..
            } => {
                let outcome = self
                    .install_gamebanana_mod(id, *game_id, *mod_id, entry.file_id, progress)
                    .await?;
                Ok(match outcome {
                    InstallOutcome::Installed { name } => {
                        StoreInstallOutcome::Installed { names: vec![name] }
                    }
                    InstallOutcome::Choose(prompt) => StoreInstallOutcome::NeedsFomod(prompt),
                })
            }
            StoreModAction::DirectNexus { domain, mod_id, .. } => {
                let file_id = entry
                    .file_id
                    .context("this Nexus entry has no downloadable file id")?;
                let link = NxmLink {
                    domain: domain.clone(),
                    mod_id: *mod_id,
                    file_id,
                    key: None,
                    expires: None,
                };
                let outcome = self.install_nexus(id, link, progress).await?;
                Ok(match outcome {
                    InstallOutcome::Installed { name } => {
                        StoreInstallOutcome::Installed { names: vec![name] }
                    }
                    InstallOutcome::Choose(prompt) => StoreInstallOutcome::NeedsFomod(prompt),
                })
            }
            StoreModAction::NexusBrowser {
                domain,
                mod_id,
                files_url,
            } => {
                let _ = self.handle_nxm_links().await;
                self.watch_nexus_browser_download(id, domain, *mod_id, &card.name)
                    .await;
                let url = match entry.file_id {
                    Some(fid) => {
                        format!(
                            "https://www.nexusmods.com/{domain}/mods/{mod_id}?tab=files&file_id={fid}"
                        )
                    }
                    None => files_url.clone(),
                };
                Ok(StoreInstallOutcome::WaitingForNxm {
                    url,
                    mod_name: card.name.clone(),
                })
            }
            StoreModAction::SteamWorkshopSubscribe { .. } => {
                self.install_store_mod_card(id, card, progress).await
            }
        }
    }

    /// Build a temporary [`StoreModCard`] for an installed [`irori_mods::ModEntry`]
    /// so clicking a row in the `Installed` tab can open the full Mod Detail page.
    pub fn store_card_from_installed(
        &self,
        entry: &irori_mods::ModEntry,
        is_nexus_premium: bool,
    ) -> Option<StoreModCard> {
        build_store_card_from_installed(entry, is_nexus_premium)
    }
}

fn build_store_card_from_installed(
    entry: &irori_mods::ModEntry,
    is_nexus_premium: bool,
) -> Option<StoreModCard> {
    let (id, provider, action) = match &entry.source {
        ModSource::Thunderstore {
            community,
            namespace,
            name,
        } => (
            format!("ts:{namespace}-{name}"),
            irori_mods::ModProviderKind::Thunderstore,
            StoreModAction::DirectThunderstore {
                community: community.clone(),
                namespace: namespace.clone(),
                name: name.clone(),
                version: entry.version.clone().unwrap_or_default(),
                dep_count: entry.dependencies.len(),
            },
        ),
        ModSource::GameBanana {
            game_id,
            mod_id,
            file_id,
        } => (
            format!("gb:{mod_id}"),
            irori_mods::ModProviderKind::GameBanana,
            StoreModAction::DirectGameBanana {
                game_id: *game_id,
                mod_id: *mod_id,
                file_id: (*file_id > 0).then_some(*file_id),
                file_name: None,
                download_url: None,
            },
        ),
        ModSource::Nexus {
            domain,
            mod_id,
            file_id,
        } => {
            let files_url = format!("https://www.nexusmods.com/{domain}/mods/{mod_id}?tab=files");
            let action = if is_nexus_premium {
                StoreModAction::DirectNexus {
                    domain: domain.clone(),
                    mod_id: *mod_id,
                    file_id: (*file_id > 0).then_some(*file_id),
                }
            } else {
                StoreModAction::NexusBrowser {
                    domain: domain.clone(),
                    mod_id: *mod_id,
                    files_url,
                }
            };
            (
                format!("nexus:{domain}:{mod_id}"),
                irori_mods::ModProviderKind::Nexus,
                action,
            )
        }
        ModSource::SteamWorkshop {
            app_id,
            published_file_id,
        } => (
            format!("workshop:{app_id}:{published_file_id}"),
            irori_mods::ModProviderKind::SteamWorkshop,
            StoreModAction::SteamWorkshopSubscribe {
                app_id: *app_id,
                published_file_id: *published_file_id,
            },
        ),
        ModSource::Archive { .. } => return None,
    };
    Some(StoreModCard {
        id,
        provider,
        name: entry.name.clone(),
        author: entry.author.clone().unwrap_or_default(),
        version: entry.version.clone(),
        summary: entry.summary.clone().unwrap_or_default(),
        icon_url: None,
        page_url: entry.source.page_url(),
        downloads: 0,
        likes: 0,
        updated_at: None,
        categories: Vec::new(),
        dependencies: entry.dependencies.clone(),
        installed_mod_id: Some(entry.id.clone()),
        installed_version: entry.version.clone(),
        has_update: false,
        action,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_entries_map_to_detail_cards_by_provider_and_skip_archives() {
        let ts = new_entry(
            "BepInExPack".into(),
            Some("5.4.2100".into()),
            ModSource::Thunderstore {
                community: "20-minutes-till-dawn".into(),
                namespace: "BepInEx".into(),
                name: "BepInExPack".into(),
            },
        );
        let ts_card = build_store_card_from_installed(&ts, false).unwrap();
        assert_eq!(ts_card.provider, irori_mods::ModProviderKind::Thunderstore);
        assert_eq!(ts_card.installed_mod_id.as_deref(), Some(ts.id.as_str()));
        assert!(matches!(
            ts_card.action,
            StoreModAction::DirectThunderstore { ref community, .. }
                if community == "20-minutes-till-dawn"
        ));

        let nexus = new_entry(
            "SkyUI".into(),
            Some("5.2".into()),
            ModSource::Nexus {
                domain: "skyrimspecialedition".into(),
                mod_id: 12604,
                file_id: 35407,
            },
        );
        let free_card = build_store_card_from_installed(&nexus, false).unwrap();
        assert!(matches!(
            free_card.action,
            StoreModAction::NexusBrowser { mod_id: 12604, .. }
        ));
        let prem_card = build_store_card_from_installed(&nexus, true).unwrap();
        assert!(matches!(
            prem_card.action,
            StoreModAction::DirectNexus {
                mod_id: 12604,
                file_id: Some(35407),
                ..
            }
        ));

        let local = new_entry(
            "ManualZip".into(),
            None,
            ModSource::Archive {
                file_name: "manual.zip".into(),
            },
        );
        assert!(build_store_card_from_installed(&local, true).is_none());
    }

    #[test]
    fn installed_dependency_version_lookups_and_dates() {
        let mut list = ModList::default();
        list.mods.push(new_entry(
            "BepInExPack".into(),
            Some("5.4.2100".into()),
            ModSource::Thunderstore {
                community: "20-minutes-till-dawn".into(),
                namespace: "BepInEx".into(),
                name: "BepInExPack".into(),
            },
        ));
        list.mods.push(new_entry(
            "Address Library".into(),
            Some("11.0".into()),
            ModSource::Nexus {
                domain: "skyrimspecialedition".into(),
                mod_id: 32444,
                file_id: 1,
            },
        ));
        assert_eq!(
            find_installed_ts_version(&list, "bepinex", "bepinexpack").as_deref(),
            Some("5.4.2100")
        );
        assert_eq!(
            find_installed_nexus_version(&list, "skyrimspecialedition", 32444).as_deref(),
            Some("11.0")
        );
        assert_eq!(format_unix_date(0), None);
        assert_eq!(
            format_unix_date(1_700_000_000).as_deref(),
            Some("2023-11-14")
        );
    }
}
