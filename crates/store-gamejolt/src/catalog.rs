//! In-memory library state and Game Jolt payload-to-domain mappers.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    BuildInfo, ExtraFile, ExtraGroup, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery,
    InstallPlatform, Runner, SessionExpired,
};
use irori_gamejolt_api::{
    Client, ClientSyncRequest, CollectionKind, Game, GameHeader, GameOverview, LibraryCollections,
    Os, extra_candidates, playable_packages, prosemirror_to_text,
};
use irori_settings_schema::AppSettings;

use crate::records::{Auth, InstalledRecord};
use crate::{os_of, session_error, trophies};

#[derive(Default)]
pub(crate) struct State {
    pub(crate) auth: Option<Auth>,
    pub(crate) raw_games: HashMap<String, Game>,
    pub(crate) installed: BTreeMap<String, InstalledRecord>,
    /// All recomposed games (including browser-only entries); `games()` filters
    /// dynamically by `game_jolt_show_browser_only` and `game_jolt`.
    pub(crate) games: Vec<Arc<GameInfo>>,
    pub(crate) by_app: HashMap<String, Arc<GameInfo>>,
}

impl State {
    pub(crate) fn recompose(&mut self) {
        let mut games: Vec<Arc<GameInfo>> = Vec::new();
        let mut seen = HashSet::new();
        let mut raw: Vec<&Game> = self.raw_games.values().collect();
        raw.sort_by_key(|g| g.id);
        for game in raw {
            let app = game.id.to_string();
            if seen.insert(app.clone()) {
                games.push(Arc::new(game_info(game, self.installed.get(&app))));
            }
        }
        // Installed games whose catalog entry disappeared stay playable/removable.
        for (app, record) in &self.installed {
            if seen.insert(app.clone()) {
                games.push(Arc::new(orphan_info(app, record)));
            }
        }
        self.by_app = games
            .iter()
            .map(|g| (g.app_name.clone(), g.clone()))
            .collect();
        self.games = games;
    }
}

pub(crate) fn game_info(game: &Game, installed: Option<&InstalledRecord>) -> GameInfo {
    let compat = game.compatibility.as_ref();
    let has_win = compat.is_some_and(|c| c.has_windows());
    let has_linux = compat.is_some_and(|c| c.has_linux());
    let has_mac = compat.is_some_and(|c| c.has_mac());
    let mut platforms = Vec::new();
    for (has, platform) in [
        (has_win, InstallPlatform::Windows),
        (has_linux, InstallPlatform::Linux),
        (has_mac, InstallPlatform::Mac),
    ] {
        if has {
            platforms.push(platform);
        }
    }
    let genres = if game.category.trim().is_empty() {
        Vec::new()
    } else {
        vec![game.category.trim().to_string()]
    };
    GameInfo {
        runner: Some(Runner::GameJolt),
        app_name: game.id.to_string(),
        title: game.title.clone(),
        developer: game.developer.as_ref().map(|u| u.name().to_string()),
        store_url: Some(game.store_url()),
        // 16:9 Game Jolt thumbnail goes in `art_wide`; header banner goes in
        // `art_background`, leaving `art_cover` free for vertical enrichment.
        art_wide: game.thumbnail_url().map(str::to_string),
        art_background: game.header_url().map(str::to_string),
        is_installed: installed.is_some(),
        install: installed.map(InstalledRecord::to_installed_info),
        installable: compat.is_some_and(|c| c.has_desktop()),
        can_run_offline: true,
        is_linux_native: has_linux,
        is_mac_native: has_mac,
        platforms,
        genres,
        release_date: game.published_on.and_then(trophies::timestamp_to_rfc3339),
        ..Default::default()
    }
    .finalize()
}

pub(crate) fn orphan_info(app: &str, record: &InstalledRecord) -> GameInfo {
    GameInfo {
        runner: Some(Runner::GameJolt),
        app_name: app.to_string(),
        title: record.title.clone(),
        is_installed: true,
        install: Some(record.to_installed_info()),
        can_run_offline: true,
        platforms: vec![record.platform],
        ..Default::default()
    }
    .finalize()
}

pub(crate) fn collection_targets(
    collections: &LibraryCollections,
    username: &str,
    settings: &AppSettings,
) -> Vec<(CollectionKind, String)> {
    let mut targets: Vec<(CollectionKind, String)> = Vec::new();
    if let Some(owned) = &collections.owned {
        let id = if owned.id.trim().is_empty() {
            username.to_string()
        } else {
            owned.id.clone()
        };
        targets.push((CollectionKind::Owned, id));
    } else if !username.is_empty() {
        targets.push((CollectionKind::Owned, username.to_string()));
    }
    if let Some(dev) = &collections.developer {
        let id = if dev.id.trim().is_empty() {
            username.to_string()
        } else {
            dev.id.clone()
        };
        targets.push((CollectionKind::Developer, id));
    }
    if settings.game_jolt_include_followed {
        let id = collections
            .followed
            .as_ref()
            .map(|c| c.id.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| username.to_string());
        if !id.is_empty() {
            targets.push((CollectionKind::Followed, id));
        }
    }
    if settings.game_jolt_include_playlists {
        for col in &collections.collections {
            // Only personal playlists, never giant subscribed third-party playlists.
            if col.collection_type.eq_ignore_ascii_case("playlist")
                && !col.from_subscription
                && !col.id.trim().is_empty()
            {
                targets.push((CollectionKind::Playlist, col.id.clone()));
            }
        }
    }
    targets
}

pub(crate) async fn fetch_collection_games(
    api: &Client,
    targets: Vec<(CollectionKind, String)>,
) -> Result<Vec<Game>> {
    let mut dedup: BTreeMap<u64, Game> = BTreeMap::new();
    for (kind, id) in targets {
        match api.collection_games(kind, &id).await {
            Ok(games) => {
                for g in games {
                    if g.id > 0 {
                        dedup.entry(g.id).or_insert(g);
                    }
                }
            }
            Err(e) => {
                let mapped = session_error(e);
                if SessionExpired::of(&mapped).is_some() {
                    return Err(mapped.context("Could not refresh the Game Jolt library"));
                }
                tracing::warn!("Game Jolt collection {kind:?} ({id}) failed: {mapped:#}");
            }
        }
    }
    Ok(dedup.into_values().collect())
}

pub(crate) fn build_extra_info(
    header: Option<&GameHeader>,
    overview: Option<&GameOverview>,
    fallback_store_url: Option<String>,
) -> ExtraInfo {
    let game = header.and_then(|h| h.game.as_ref());
    let description = game
        .and_then(|g| g.description_content.as_deref())
        .and_then(prosemirror_to_text)
        .or_else(|| overview.and_then(|o| o.meta_description.clone()));
    let short_description = overview.and_then(|o| o.meta_description.clone());
    let screenshots: Vec<String> = overview
        .map(|o| {
            o.media_items
                .iter()
                .filter(|m| m.item_type.eq_ignore_ascii_case("image"))
                .filter_map(|m| m.best_url().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let genres = game
        .map(|g| g.category.trim().to_string())
        .filter(|c| !c.is_empty())
        .into_iter()
        .collect();
    let store_url = game.map(Game::store_url).or(fallback_store_url);
    let release_date = game
        .and_then(|g| g.published_on)
        .and_then(trophies::timestamp_to_rfc3339);

    ExtraInfo {
        description,
        short_description,
        release_date,
        store_url,
        genres,
        screenshots,
        ..Default::default()
    }
}

pub(crate) fn build_install_info(
    app_name: &str,
    title: String,
    platform: InstallPlatform,
    os: Os,
    overview: &GameOverview,
    query: &InstallInfoQuery,
    resumable: bool,
) -> Result<InstallInfo> {
    let candidates = playable_packages(overview, os);
    if candidates.is_empty() {
        let has_paid_only = overview
            .builds
            .iter()
            .any(|b| b.is_active_downloadable() && b.supports(os))
            && overview
                .packages
                .iter()
                .any(|p| !irori_gamejolt_api::is_package_accessible(p, &overview.sellables));
        if has_paid_only {
            bail!("{title} requires purchase on gamejolt.com before installing.");
        }
        bail!("{title} has no {} download on Game Jolt", platform.label());
    }
    let chosen_pkg_id = query.build.as_deref().and_then(|s| s.parse::<u64>().ok());
    let selected = chosen_pkg_id
        .and_then(|pid| candidates.iter().find(|c| c.package.id == pid))
        .or_else(|| candidates.first())
        .context("No installable Game Jolt package found")?;
    let builds = if candidates.len() > 1 {
        candidates
            .iter()
            .map(|c| BuildInfo {
                build_id: c.package.id.to_string(),
                version_name: c.display_name(&title),
                date: c
                    .release
                    .as_ref()
                    .and_then(|r| trophies::timestamp_to_rfc3339(r.published_on))
                    .unwrap_or_default(),
                branch: None,
            })
            .collect()
    } else {
        Vec::new()
    };
    let download_size = selected.build.filesize();
    let disk_size = download_size.saturating_mul(2);
    Ok(InstallInfo {
        app_name: app_name.to_string(),
        title,
        platform,
        download_size,
        disk_size,
        version: selected.version(),
        builds,
        is_native: !platform.needs_wine(),
        resumable,
        ..Default::default()
    })
}

pub(crate) async fn check_updates(
    api: &Client,
    records: Vec<(String, InstalledRecord)>,
) -> Result<Vec<String>> {
    // Group installed builds by their installed platform so Windows builds
    // played via Proton on Linux query Windows updates, not Linux builds.
    let mut by_os: HashMap<Os, Vec<(String, InstalledRecord)>> = HashMap::new();
    for (app, rec) in records {
        if let Ok(os) = os_of(rec.platform) {
            by_os.entry(os).or_default().push((app, rec));
        }
    }

    let mut updatable = Vec::new();
    for (os, group) in by_os {
        let mut req = ClientSyncRequest {
            games: HashMap::new(),
            builds: HashMap::new(),
            os: os.client_sync_os().to_string(),
            arch: "64".to_string(),
        };
        for (_, rec) in &group {
            if rec.game_id > 0 {
                req.games
                    .insert(rec.game_id.to_string(), rec.build_modified_on);
            }
            req.builds
                .insert(rec.build_id.to_string(), rec.build_modified_on);
        }
        match api.client_sync(&req).await {
            Ok(resp) => {
                for upd in resp.update_builds {
                    for (app, rec) in &group {
                        if rec.package_id == upd.package_id
                            && upd.new_build_id > 0
                            && upd.new_build_id != rec.build_id
                            && !updatable.contains(app)
                        {
                            updatable.push(app.clone());
                        }
                    }
                }
            }
            Err(e) => {
                let mapped = session_error(e);
                if SessionExpired::of(&mapped).is_some() {
                    return Err(mapped);
                }
                tracing::warn!("Game Jolt client_sync ({os:?}) failed: {mapped:#}");
            }
        }
    }
    Ok(updatable)
}

pub(crate) fn build_extras(overview: &GameOverview) -> Vec<ExtraFile> {
    extra_candidates(overview)
        .into_iter()
        .map(|c| {
            let name = if !c.package_title.trim().is_empty() {
                c.package_title
            } else {
                c.build.filename().to_string()
            };
            ExtraFile {
                id: c.build.id.to_string(),
                name,
                group: ExtraGroup::Goodie,
                category: String::new(),
                size: c.build.filesize(),
                platform: None,
                language: None,
                version: None,
                part: None,
            }
        })
        .collect()
}
