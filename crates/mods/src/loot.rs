//! Bethesda plugin sorting with libloot, the library the LOOT application is
//! built on, and LOOT's masterlists.
//!
//! The mods are usually not in the game folder while sorting, so their
//! plugins are read where Irori keeps them. Sorting only reads: it returns
//! the order, and nothing in the game or its prefix is written.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;
#[cfg(feature = "loot")]
use libloot::{Game as LootGame, GameType};

#[cfg(feature = "loot")]
use crate::bethesda::{self, is_plugin};
use crate::bethesda::{Game, Places};

/// Masterlist branch matching the libloot version.
const BRANCH: &str = "v0.29";
const BASE_URL: &str = "https://raw.githubusercontent.com/loot";
/// A cached list younger than this isn't fetched again.
const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_LIST_BYTES: usize = 16 * 1024 * 1024;

/// The masterlist and the prelude it builds on, as cached files.
#[derive(Debug, Clone)]
pub struct Masterlist {
    pub list: PathBuf,
    pub prelude: PathBuf,
}

fn repository(game: Game) -> &'static str {
    match game {
        Game::Oblivion => "oblivion",
        Game::Fallout3 => "fallout3",
        Game::FalloutNv => "falloutnv",
        Game::Skyrim => "skyrim",
        Game::SkyrimSe => "skyrimse",
        Game::SkyrimVr => "skyrimvr",
        Game::Fallout4 => "fallout4",
        Game::Fallout4Vr => "fallout4vr",
        Game::Starfield => "starfield",
    }
}

#[cfg(feature = "loot")]
fn game_type(game: Game) -> GameType {
    match game {
        Game::Oblivion => GameType::Oblivion,
        Game::Fallout3 => GameType::Fallout3,
        Game::FalloutNv => GameType::FalloutNV,
        Game::Skyrim => GameType::Skyrim,
        Game::SkyrimSe => GameType::SkyrimSE,
        Game::SkyrimVr => GameType::SkyrimVR,
        Game::Fallout4 => GameType::Fallout4,
        Game::Fallout4Vr => GameType::Fallout4VR,
        Game::Starfield => GameType::Starfield,
    }
}

/// Download `url` over `path` unless it is recent. A failed download keeps
/// an older copy.
async fn refresh(client: &reqwest::Client, url: &str, path: &Path) -> Result<()> {
    let age = tokio::fs::metadata(path)
        .await
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok());
    if age.is_some_and(|a| a < MAX_AGE) {
        return Ok(());
    }
    let fetched: Result<Vec<u8>> = async {
        let mut response = client
            .get(url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(reqwest::Error::without_url)?;
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        {
            if body.len() + chunk.len() > MAX_LIST_BYTES {
                bail!("the list is too large");
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
    .await;
    match fetched {
        Ok(body) => json_store::write_bytes(path, &body),
        Err(e) if age.is_some() => {
            tracing::warn!("keeping the cached LOOT list: {e:#}");
            Ok(())
        }
        Err(e) => Err(e).context("downloading LOOT's masterlist"),
    }
}

/// LOOT's masterlist for `game`, cached in `cache`.
pub async fn masterlist(client: &reqwest::Client, game: Game, cache: &Path) -> Result<Masterlist> {
    tokio::fs::create_dir_all(cache)
        .await
        .with_context(|| format!("creating {}", cache.display()))?;
    let lists = Masterlist {
        list: cache.join("masterlist.yaml"),
        prelude: cache.join("prelude.yaml"),
    };
    let repo = repository(game);
    refresh(
        client,
        &format!("{BASE_URL}/{repo}/{BRANCH}/masterlist.yaml"),
        &lists.list,
    )
    .await?;
    refresh(
        client,
        &format!("{BASE_URL}/prelude/{BRANCH}/prelude.yaml"),
        &lists.prelude,
    )
    .await?;
    Ok(lists)
}

/// `plugins` in the order `sorted` names them. Plugins it doesn't name (new
/// since the sort) load last, keeping their order among themselves.
pub fn in_sorted_order(mut plugins: Vec<String>, sorted: &[String]) -> Vec<String> {
    if !sorted.is_empty() {
        plugins.sort_by_key(|p| {
            sorted
                .iter()
                .position(|s| s.eq_ignore_ascii_case(p))
                .unwrap_or(usize::MAX)
        });
    }
    plugins
}

/// The mods in the order of their plugins. `mods` holds each mod's id and the
/// position of its first plugin in the load order (`None` for a mod without
/// plugins). Mods with plugins take each other's places by position; the
/// others stay where they are, so only what LOOT says moves.
pub fn mods_by_plugin_position(mods: &[(String, Option<usize>)]) -> Vec<String> {
    let mut with: Vec<&(String, Option<usize>)> = mods.iter().filter(|m| m.1.is_some()).collect();
    with.sort_by_key(|m| m.1);
    let mut with = with.into_iter();
    mods.iter()
        .map(|m| match m.1 {
            Some(_) => with.next().map_or(&m.0, |w| &w.0).clone(),
            None => m.0.clone(),
        })
        .collect()
}

#[cfg(feature = "loot")]
fn file_name(path: &Path) -> Option<&str> {
    path.file_name().and_then(|n| n.to_str())
}

/// Sort the mods' plugins as LOOT would, and return their names in load
/// order. `mods` are the plugin files of the enabled mods in their current
/// load order. Blocking, and reads every plugin of the game.
#[cfg(feature = "loot")]
pub fn sort(
    game: Game,
    game_dir: &Path,
    data_dir: &Path,
    places: &Places,
    edition: Option<&str>,
    mods: &[PathBuf],
    masterlist: &Masterlist,
) -> Result<Vec<String>> {
    let local = bethesda::local_dir(game, &places.local_app_data, edition);
    let mut loot =
        LootGame::with_local_path(game_type(game), game_dir, &local).context("starting LOOT")?;
    loot.database()
        .write()
        .map_err(|_| anyhow::anyhow!("LOOT's database is unusable"))?
        .load_masterlist_with_prelude(&masterlist.list, &masterlist.prelude)
        .context("reading LOOT's masterlist")?;

    // A later mod providing the same plugin wins.
    let mut ours: Vec<PathBuf> = Vec::new();
    for path in mods {
        let Some(name) = file_name(path).filter(|n| is_plugin(n)) else {
            continue;
        };
        ours.retain(|p| !file_name(p).is_some_and(|n| n.eq_ignore_ascii_case(name)));
        ours.push(path.clone());
    }
    if ours.is_empty() {
        bail!("the enabled mods have no plugins to sort");
    }
    let provided = |name: &str| {
        ours.iter()
            .any(|p| file_name(p).is_some_and(|n| n.eq_ignore_ascii_case(name)))
    };

    // The game's own plugins: LOOT needs them as masters of the mods'.
    let mut installed: Vec<PathBuf> = std::fs::read_dir(data_dir)
        .with_context(|| format!("reading {}", data_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            file_name(p).is_some_and(|n| is_plugin(n) && !provided(n)) && loot.is_valid_plugin(p)
        })
        .collect();
    installed.sort();

    let folders: Vec<PathBuf> = ours
        .iter()
        .rev()
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .collect();
    loot.set_additional_data_paths(folders)
        .map_err(|_| anyhow::anyhow!("LOOT's database is unusable"))?;

    let all: Vec<PathBuf> = installed.iter().chain(&ours).cloned().collect();
    let paths: Vec<&Path> = all.iter().map(PathBuf::as_path).collect();
    loot.load_plugins(&paths).context("reading the plugins")?;
    let names: Vec<&str> = all.iter().filter_map(|p| file_name(p)).collect();
    let sorted = loot.sort_plugins(&names).context("sorting the plugins")?;
    Ok(sorted.into_iter().filter(|n| provided(n)).collect())
}

/// Fallback when compiled without the `loot` (`libloot`) feature.
#[cfg(not(feature = "loot"))]
pub fn sort(
    _game: Game,
    _game_dir: &Path,
    _data_dir: &Path,
    _places: &Places,
    _edition: Option<&str>,
    _mods: &[PathBuf],
    _masterlist: &Masterlist,
) -> Result<Vec<String>> {
    bail!("LOOT plugin sorting is disabled in this build (compiled without the `loot` feature)")
}

#[cfg(test)]
mod tests;
