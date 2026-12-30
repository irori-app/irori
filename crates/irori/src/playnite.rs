//! Importing a Playnite library (Windows): reads it with
//! [`irori_extras::playnite`] (read-only) and applies the plan. Games of
//! stores Irori lists itself are matched to them, by id or else by install
//! folder; every other installed game becomes an added game that Playnite
//! starts (`playnite://playnite/start/<id>`), with its cover and background.
//! Favourites, hidden store games, categories, playtime and last played
//! dates come along. Every game that is not imported is reported with the
//! reason.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{GameId, GameInfo, Runner, Store as _};
use irori_extras::playnite::{self, PlayniteDirs, PlayniteGame, PlayniteKind, PlayniteSkip};
use irori_services::Backend;
use irori_sideload::{SideloadApp, SideloadPlatform, SideloadStore};
use irori_ui::hooks::{LutrisSkip, LutrisSummary};

/// Import the Playnite whose program the `playnite://` link opens.
pub async fn import(
    backend: &Backend,
    sideload: Option<Arc<SideloadStore>>,
) -> Result<LutrisSummary> {
    anyhow::ensure!(
        cfg!(windows),
        "Playnite runs on Windows; there is no Playnite library to import here"
    );
    let custom = backend.settings.app().launcher_paths.playnite_path();
    let dirs =
        irori_core::task::spawn_blocking(move || PlayniteDirs::discover_with(custom.as_deref()))
            .await
            .context("looking for Playnite stopped")?
            .context("No Playnite library was found on this computer")?;
    let plan = playnite::plan_async(dirs).await?;
    let mut summary = LutrisSummary {
        launcher: Some("Playnite".into()),
        ..Default::default()
    };
    summary.warnings.extend(plan.warnings);
    let library = backend.library();
    let games: Vec<Arc<GameInfo>> = library.all_games().cloned().collect();
    for game in plan.games {
        summary.found += 1;
        apply_game(backend, sideload.as_deref(), &games, game, &mut summary).await;
    }
    backend.refresh_all(false).await;
    Ok(summary)
}

async fn apply_game(
    backend: &Backend,
    sideload: Option<&SideloadStore>,
    library: &[Arc<GameInfo>],
    game: PlayniteGame,
    summary: &mut LutrisSummary,
) {
    let skip = |summary: &mut LutrisSummary, reason: &str, detail: Option<String>| {
        summary.skipped.push(LutrisSkip {
            title: game.name.clone(),
            reason: reason.to_string(),
            detail,
        });
    };
    let id = match &game.kind {
        PlayniteKind::Store {
            runner,
            app_name,
            store,
            account,
        } => {
            let bnet_enabled = backend.settings.app().battlenet;
            let found = resolve_store_game(library, runner, app_name, bnet_enabled).or_else(|| {
                game.install_dir
                    .as_deref()
                    .and_then(|dir| same_folder(library, dir))
            });
            match found {
                Some(id) => {
                    summary.matched += 1;
                    id
                }
                None if !game.installed => {
                    skip(summary, PlayniteSkip::NotInstalled.id(), None);
                    return;
                }
                None if *account => {
                    summary.store_games.push((game.name.clone(), store.clone()));
                    return;
                }
                None => {
                    skip(summary, "storeGameMissing", Some(store.clone()));
                    return;
                }
            }
        }
        PlayniteKind::Playnite { link, install_dir } => {
            // A game another store of Irori's already has in this folder
            // (one Playnite added by hand) is matched, not added twice.
            if let Some(id) = same_folder(library, install_dir) {
                summary.matched += 1;
                apply_user_data(backend, &id, &game, summary);
                return;
            }
            let Some(store) = sideload else {
                skip(summary, "unavailable", None);
                return;
            };
            match add_app(store, &game, link, install_dir).await {
                Ok(id) => {
                    summary.imported += 1;
                    id
                }
                Err(e) => {
                    skip(summary, "failed", Some(format!("{e:#}")));
                    return;
                }
            }
        }
        PlayniteKind::Skipped { reason } => {
            let detail = match reason {
                PlayniteSkip::FolderMissing(p) => Some(p.display().to_string()),
                _ => None,
            };
            skip(summary, reason.id(), detail);
            return;
        }
    };
    apply_user_data(backend, &id, &game, summary);
}

/// Map a legacy `launchers/battlenet:<code>` product code to its canonical
/// native Battle.net product code.
fn canonical_battlenet_code(code: &str) -> &str {
    match code.to_ascii_lowercase().as_str() {
        "lazarus" => "lazr",
        "prometheus" => "pro",
        "diablo3" => "d3",
        "hs_beta" => "hsb",
        "heroes" => "hero",
        _ => code,
    }
}

/// Match a Playnite store game to Irori's library. When native Battle.net is
/// enabled, legacy `launchers/battlenet:*` entries resolve against native
/// `Runner::BattleNet` first so imported playtime and categories land on the
/// visible native game.
fn resolve_store_game(
    library: &[Arc<GameInfo>],
    runner: &Runner,
    app_name: &str,
    bnet_enabled: bool,
) -> Option<GameId> {
    if bnet_enabled
        && *runner == Runner::Launchers
        && let Some(raw_code) = app_name.strip_prefix("battlenet:")
    {
        let canonical = canonical_battlenet_code(raw_code);
        if let Some(found) = library.iter().find(|g| {
            g.runner() == Runner::BattleNet
                && (g.app_name.eq_ignore_ascii_case(canonical)
                    || g.app_name.eq_ignore_ascii_case(raw_code))
        }) {
            return Some(found.id());
        }
    }
    library
        .iter()
        .any(|g| g.runner() == *runner && g.app_name == *app_name)
        .then(|| GameId::new(runner.clone(), app_name))
}

/// The installed library game, other than an added one, whose folder is
/// `dir` (letter case and separators aside, as Windows compares them).
fn same_folder(library: &[Arc<GameInfo>], dir: &Path) -> Option<GameId> {
    let key = folder_key(&dir.to_string_lossy())?;
    library
        .iter()
        .filter(|g| g.is_installed && g.runner() != Runner::Sideload)
        .find(|g| {
            g.install
                .as_ref()
                .and_then(|i| folder_key(&i.install_path))
                .is_some_and(|k| k == key)
        })
        .map(|g| g.id())
}

fn folder_key(path: &str) -> Option<String> {
    let key = path
        .trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase();
    // A drive's root alone names no game.
    (key.len() > 3).then_some(key)
}

/// Add the game, or find the one an earlier import added for the same link.
async fn add_app(
    store: &SideloadStore,
    game: &PlayniteGame,
    link: &str,
    install_dir: &Path,
) -> Result<GameId> {
    if let Some(existing) = store.games().into_iter().find(|g| {
        store
            .app(&g.app_name)
            .is_some_and(|a| a.launch_link.as_deref() == Some(link))
    }) {
        return Ok(existing.id());
    }
    store
        .add_app(SideloadApp {
            title: game.name.clone(),
            platform: SideloadPlatform::Windows,
            install_folder: Some(install_dir.to_path_buf()),
            launch_link: Some(link.to_string()),
            cover_art: game.cover.clone(),
            background_art: game.background.clone(),
            ..Default::default()
        })
        .await
}

fn apply_user_data(
    backend: &Backend,
    id: &GameId,
    game: &PlayniteGame,
    summary: &mut LutrisSummary,
) {
    crate::lutris::apply_imported_user_data(
        backend,
        id,
        crate::lutris::ImportedUserData {
            favourite: game.favourite,
            hidden: game.hidden,
            categories: &game.categories,
            playtime_minutes: game.playtime_minutes,
            last_played: game.last_played.as_deref(),
            cover: None,
        },
        summary,
    );
}

#[cfg(test)]
#[path = "playnite_tests.rs"]
mod tests;
