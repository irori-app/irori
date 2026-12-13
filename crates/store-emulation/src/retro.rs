//! RetroAchievements for the ROM library: the ROM library's account is a
//! RetroAchievements one (a username and Web API key, kept through
//! `irori_secrets`). It is optional and only adds achievements.
//!
//! A game is matched by the hash RetroAchievements gives its file
//! ([`irori_retroachievements_api::hash`]), against the list of the
//! console's games and their hashes. Hashes are cached by file size and
//! modification time, console lists for a week, progress for a quarter of
//! an hour; nothing is fetched until a game's achievements are asked for.
//!
//! [`sign_in_emulators`] signs RetroArch and the standalone emulators in to
//! the same account with the token RetroAchievements gives emulators.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context as _, Result};
use irori_core::achievement_cache::AchievementCache;
use irori_core::{
    Achievement, AchievementKind, AchievementSignal, AchievementSource, GameId,
    GameSettingsOverrides, Paths, Runner, UserInfo, json_store, util,
};
use irori_engines::cheevos;
use irori_file_achievements::emulators::{self as local_trophies, EmulatorRoots};
use irori_retroachievements_api::model::{hash_index, rfc3339};
use irori_retroachievements_api::{
    Client, Credentials, Endpoints, GameProgress, badge_url, console_for, hash, locked_badge_url,
};

use crate::RomEntry;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

/// How long a game's progress is served without asking.
const PROGRESS_MAX_AGE_SECS: u64 = 15 * 60;
/// How long a console's list of games is kept.
const GAMES_MAX_AGE_SECS: u64 = 7 * 24 * 3600;
/// The account's slot in [`irori_core::StoreAccount`].
pub const SLOT: &str = "retroachievements";

/// The saved account. `Debug` leaves the key out.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Account {
    pub username: String,
    pub api_key: String,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

impl Account {
    fn credentials(&self) -> Credentials {
        Credentials {
            username: self.username.clone(),
            api_key: self.api_key.clone(),
        }
    }
}

/// What [`irori_core::Store::login`] takes for the ROM library: the
/// username and Web API key, as JSON.
pub fn login_input(username: &str, api_key: &str) -> String {
    serde_json::json!({"username": username.trim(), "apiKey": api_key.trim()}).to_string()
}

fn parse_login_input(input: &str) -> Result<Account> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        username: String,
        api_key: String,
    }
    let i: Input = irori_core::json_store::from_str(input.trim())
        .context("Sign in to RetroAchievements with your username and Web API key")?;
    let account = Account {
        username: i.username.trim().to_string(),
        api_key: i.api_key.trim().to_string(),
    };
    if account.username.is_empty() {
        anyhow::bail!("Enter your RetroAchievements username");
    }
    if !irori_retroachievements_api::is_api_key(&account.api_key) {
        anyhow::bail!(
            "That is not a RetroAchievements Web API key: it has 32 letters and digits and is shown in the site's settings"
        );
    }
    Ok(account)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct HashEntry {
    size: u64,
    modified: u64,
    hash: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct GameIndex {
    at: u64,
    /// Hash to game id.
    games: BTreeMap<String, u64>,
    /// Game id to total achievement count (from `API_GetGameList`).
    #[serde(default)]
    counts: BTreeMap<u64, u64>,
    /// Game id to RetroAchievements title (from `API_GetGameList`).
    #[serde(default)]
    titles: BTreeMap<u64, String>,
}

/// RetroAchievements state of the ROM library store.
pub(crate) struct Retro {
    client: Option<Client>,
    account_file: PathBuf,
    cache_dir: PathBuf,
    account: RwLock<Option<Account>>,
    progress: AchievementCache,
}

impl Retro {
    pub fn new(config_dir: &Path, cache_dir: &Path, endpoints: Endpoints) -> Self {
        Self {
            client: Client::with_endpoints(endpoints)
                .inspect_err(|e| tracing::warn!("RetroAchievements client: {e:#}"))
                .ok(),
            account_file: config_dir.join("retroachievements.json"),
            cache_dir: cache_dir.join("retroachievements"),
            account: RwLock::new(None),
            progress: AchievementCache::new(
                cache_dir.join("retroachievements").join("progress.json"),
                PROGRESS_MAX_AGE_SECS,
            ),
        }
    }

    fn client(&self) -> Result<&Client> {
        self.client
            .as_ref()
            .context("Irori couldn't set up its connection to RetroAchievements")
    }

    /// Read the saved account (disk only).
    pub async fn load(&self) {
        let path = self.account_file.clone();
        let account =
            irori_core::task::spawn_blocking(move || irori_secrets::load::<Account>(&path))
                .await
                .ok()
                .flatten();
        *self.account.write() = account;
    }

    pub fn user(&self) -> Option<UserInfo> {
        self.account.read().as_ref().map(|a| UserInfo {
            account_id: a.username.clone(),
            display_name: a.username.clone(),
        })
    }

    /// Check the username and key with RetroAchievements, then keep them.
    pub async fn login(&self, input: &str) -> Result<UserInfo> {
        let account = parse_login_input(input)?;
        let profile = self.client()?.user_profile(&account.credentials()).await?;
        let account = Account {
            username: profile.user,
            ..account
        };
        let path = self.account_file.clone();
        let saved = account.clone();
        irori_core::task::spawn_blocking(move || irori_secrets::write_json(&path, &saved))
            .await
            .context("saving the sign-in stopped")?
            .context("Could not save the RetroAchievements sign-in")?;
        let user = UserInfo {
            account_id: account.username.clone(),
            display_name: account.username.clone(),
        };
        *self.account.write() = Some(account);
        Ok(user)
    }

    pub async fn logout(&self) -> Result<()> {
        *self.account.write() = None;
        let path = self.account_file.clone();
        irori_core::task::spawn_blocking(move || match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        })
        .await
        .context("signing out stopped")?
        .context("Could not remove the RetroAchievements sign-in")?;
        self.progress.clear().await;
        Ok(())
    }

    pub async fn forget(&self, app_name: &str) {
        self.progress.forget(app_name).await
    }

    /// The hash of `file` for `system`, from the cache when the file is
    /// unchanged. Blocking work runs on the blocking pool.
    async fn hash_of(&self, system: &str, file: &Path) -> Result<Option<String>> {
        let Some(console) = console_for(system) else {
            return Ok(None);
        };
        let cache = self.cache_dir.join("hashes.json");
        let file = file.to_path_buf();
        irori_core::task::spawn_blocking(move || -> Result<Option<String>> {
            let meta = std::fs::metadata(&file)
                .with_context(|| format!("could not read {}", file.display()))?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let key = file.to_string_lossy().to_string();
            let mut all: HashMap<String, HashEntry> = json_store::read_or_default(&cache);
            if let Some(e) = all.get(&key)
                && e.size == meta.len()
                && e.modified == modified
            {
                return Ok(Some(e.hash.clone()));
            }
            let hash = match hash_game_file(console.method, &file) {
                Ok(h) => h,
                Err(e) => {
                    tracing::debug!("no RetroAchievements hash for {}: {e:#}", file.display());
                    return Ok(None);
                }
            };
            all.insert(
                key,
                HashEntry {
                    size: meta.len(),
                    modified,
                    hash: hash.clone(),
                },
            );
            if let Err(e) = json_store::write(&cache, &all) {
                tracing::warn!("saving RetroAchievements hashes: {e:#}");
            }
            Ok(Some(hash))
        })
        .await
        .context("hashing the game stopped")?
    }

    /// The cached console game index (hash -> game id, game id -> total count).
    async fn game_index(&self, account: &Account, console: u32) -> Result<GameIndex> {
        let path = self.cache_dir.join(format!("games-{console}.json"));
        let read = path.clone();
        let cached: Option<GameIndex> = irori_core::task::spawn_blocking(move || {
            json_store::read::<GameIndex>(&read).ok().flatten()
        })
        .await
        .ok()
        .flatten();
        if let Some(index) = cached
            .as_ref()
            .filter(|i| util::unix_now().saturating_sub(i.at) < GAMES_MAX_AGE_SECS)
        {
            return Ok(index.clone());
        }
        let list = match self
            .client()?
            .game_list(&account.credentials(), console)
            .await
        {
            Ok(list) => list,
            Err(e) => {
                return match cached {
                    Some(index) => Ok(index),
                    None => Err(e),
                };
            }
        };
        let counts = list
            .iter()
            .map(|g| (g.id, g.num_achievements))
            .collect::<BTreeMap<_, _>>();
        let titles = list
            .iter()
            .filter(|g| !g.title.trim().is_empty())
            .map(|g| (g.id, g.title.clone()))
            .collect::<BTreeMap<_, _>>();
        let index = GameIndex {
            at: util::unix_now(),
            games: hash_index(&list),
            counts,
            titles,
        };
        let to_save = index.clone();
        let _ = irori_core::task::spawn_blocking(move || json_store::write(&path, &to_save)).await;
        Ok(index)
    }

    /// The RetroAchievements game a hash belongs to, from the console's list.
    async fn game_id(&self, account: &Account, console: u32, hash: &str) -> Result<Option<u64>> {
        let index = self.game_index(account, console).await?;
        Ok(index.games.get(hash).copied())
    }

    /// Search cached RetroAchievements games for `system` matching `query`
    /// (fetches the console list once when signed in and titles are absent).
    pub async fn search_games(
        &self,
        system: &str,
        query: &str,
    ) -> Vec<irori_core::AchievementGameCandidate> {
        let Some(console) = console_for(system) else {
            return Vec::new();
        };
        let path = self.cache_dir.join(format!("games-{}.json", console.id));
        let read = path.clone();
        let cached: Option<GameIndex> = irori_core::task::spawn_blocking(move || {
            json_store::read::<GameIndex>(&read).ok().flatten()
        })
        .await
        .ok()
        .flatten();
        let index = match cached {
            Some(idx) if !idx.titles.is_empty() => idx,
            _ => {
                let account = self.account.read().clone();
                match account {
                    Some(account) => match self.game_index(&account, console.id).await {
                        Ok(idx) => idx,
                        Err(_) => return Vec::new(),
                    },
                    None => return Vec::new(),
                }
            }
        };
        let needle = query.trim().to_ascii_lowercase();
        let words: Vec<&str> = needle.split_whitespace().collect();
        let mut ranked: Vec<(u8, irori_core::AchievementGameCandidate)> = index
            .titles
            .iter()
            .filter_map(|(&id, title)| {
                let lower = title.to_ascii_lowercase();
                let rank = if needle.is_empty() {
                    2
                } else if lower == needle {
                    0
                } else if lower.starts_with(&needle) {
                    1
                } else if lower.contains(&needle) {
                    2
                } else if !words.is_empty() && words.iter().all(|w| lower.contains(w)) {
                    3
                } else {
                    return None;
                };
                Some((
                    rank,
                    irori_core::AchievementGameCandidate {
                        id,
                        title: title.clone(),
                        achievements: index.counts.get(&id).copied().unwrap_or(0),
                    },
                ))
            })
            .collect();
        irori_core::util::sort_by(&mut ranked, |(ra, a), (rb, b)| {
            ra.cmp(rb)
                .then_with(|| b.achievements.cmp(&a.achievements))
                .then_with(|| a.title.cmp(&b.title))
        });
        ranked.truncate(12);
        ranked.into_iter().map(|(_, c)| c).collect()
    }

    /// Achievements of `entry`: checks local PS3/PS4 emulator trophy sets first,
    /// then RetroAchievements via explicit `manual_ra_id`, RomM's `ra_id` (even
    /// before local install), RomM's `md5_hash` (for whole-file systems), or
    /// local file hashing.
    pub async fn achievements_for(
        &self,
        entry: &RomEntry,
        manual_ra_id: Option<u64>,
    ) -> Result<Vec<Achievement>> {
        let romm_uninstalled = entry.romm.as_ref().is_some_and(|r| !r.installed);
        if !romm_uninstalled && matches!(entry.system.as_str(), "ps3" | "ps4") {
            let system = entry.system.clone();
            let path = entry.path.clone();
            let title = entry.title.clone();
            let local = irori_core::task::spawn_blocking(move || {
                local_trophies::discover_for_game(&system, &path, &title, &EmulatorRoots::current())
                    .map(|set| set.achievements)
            })
            .await
            .ok()
            .flatten();
            if let Some(list) = local
                && !list.is_empty()
            {
                return Ok(list);
            }
        }

        let explicit_ra_id = manual_ra_id.filter(|&id| id > 0).or_else(|| {
            entry
                .romm
                .as_ref()
                .and_then(|r| r.ra_id)
                .filter(|&id| id > 0)
        });
        if let Some(ra_game_id) = explicit_ra_id {
            return self.achievements_by_id(&entry.app_name, ra_game_id).await;
        }
        if romm_uninstalled {
            if let Some(md5) = entry
                .romm
                .as_ref()
                .and_then(|r| r.md5_hash.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && let Some(console) = console_for(&entry.system)
                && console.method == hash::Method::Whole
            {
                return self
                    .achievements_by_hash(&entry.app_name, console.id, &md5.to_ascii_lowercase())
                    .await;
            }
            return Ok(Vec::new());
        }
        // Multi-disc games are known by their first disc.
        let file = entry.discs.first().unwrap_or(&entry.path);
        if file.is_dir() {
            return Ok(Vec::new());
        }
        self.achievements(&entry.app_name, &entry.system, file)
            .await
    }

    /// Achievements for an explicit RetroAchievements game id (manual link or
    /// RomM `ra_id`), independent of local ROM files or system hashers.
    pub async fn achievements_by_id(
        &self,
        app_name: &str,
        ra_game_id: u64,
    ) -> Result<Vec<Achievement>> {
        let Some(account) = self.account.read().clone() else {
            return Ok(Vec::new());
        };
        if ra_game_id == 0 {
            return Ok(Vec::new());
        }
        let variant = format!("ra:{ra_game_id}");
        let cached = self.progress.get(app_name, &variant).await;
        if let Some(c) = cached.as_ref().filter(|c| c.fresh) {
            return Ok(c.list.clone());
        }
        let fetched = self
            .client()?
            .game_progress(&account.credentials(), ra_game_id)
            .await
            .map(|p| map_progress(&p));
        match fetched {
            Ok(list) => {
                self.progress.put(app_name, &variant, &list).await;
                Ok(list)
            }
            Err(e) => match cached {
                Some(c) => {
                    tracing::debug!("RetroAchievements of {app_name}: {e:#}");
                    Ok(c.list)
                }
                None => Err(e),
            },
        }
    }

    async fn achievements_by_hash(
        &self,
        app_name: &str,
        console_id: u32,
        rom_hash: &str,
    ) -> Result<Vec<Achievement>> {
        let Some(account) = self.account.read().clone() else {
            return Ok(Vec::new());
        };
        let cached = self.progress.get(app_name, "").await;
        if let Some(c) = cached.as_ref().filter(|c| c.fresh) {
            return Ok(c.list.clone());
        }
        let fetched = async {
            let Some(game) = self.game_id(&account, console_id, rom_hash).await? else {
                return Ok(Vec::new());
            };
            let progress = self
                .client()?
                .game_progress(&account.credentials(), game)
                .await?;
            anyhow::Ok(map_progress(&progress))
        }
        .await;
        match fetched {
            Ok(list) => {
                self.progress.put(app_name, "", &list).await;
                Ok(list)
            }
            Err(e) => match cached {
                Some(c) => {
                    tracing::debug!("RetroAchievements of {app_name}: {e:#}");
                    Ok(c.list)
                }
                None => Err(e),
            },
        }
    }

    /// Achievements of the game in `file`: empty without an account, for a
    /// system RetroAchievements doesn't cover, or a file it doesn't know.
    pub async fn achievements(
        &self,
        app_name: &str,
        system: &str,
        file: &Path,
    ) -> Result<Vec<Achievement>> {
        let Some(account) = self.account.read().clone() else {
            return Ok(Vec::new());
        };
        let Some(console) = console_for(system) else {
            return Ok(Vec::new());
        };
        let cached = self.progress.get(app_name, "").await;
        if let Some(c) = cached.as_ref().filter(|c| c.fresh) {
            return Ok(c.list.clone());
        }
        let fetched = async {
            let Some(hash) = self.hash_of(system, file).await? else {
                return Ok(Vec::new());
            };
            let Some(game) = self.game_id(&account, console.id, &hash).await? else {
                return Ok(Vec::new());
            };
            let progress = self
                .client()?
                .game_progress(&account.credentials(), game)
                .await?;
            anyhow::Ok(map_progress(&progress))
        }
        .await;
        match fetched {
            Ok(list) => {
                self.progress.put(app_name, "", &list).await;
                Ok(list)
            }
            Err(e) => match cached {
                Some(c) => {
                    tracing::debug!("RetroAchievements of {app_name}: {e:#}");
                    Ok(c.list)
                }
                None => Err(e),
            },
        }
    }
}

/// Read an explicit `GameSettings::ra_game_id` (`iroriRaGameId`) override from
/// disk when process paths have been initialized.
pub(crate) async fn manual_ra_game_id(app_name: &str) -> Option<u64> {
    let paths = Paths::try_get()?;
    let path = paths.game_settings_file(&GameId::new(Runner::Emulation, app_name));
    irori_core::task::spawn_blocking(move || {
        json_store::read_or_default::<GameSettingsOverrides>(&path).ra_game_id()
    })
    .await
    .ok()
    .flatten()
}

/// Watchable local trophy files for PS3/PS4 emulators (`AchievementSignal::Files`).
pub(crate) async fn achievement_signal_for(entry: &RomEntry) -> AchievementSignal {
    if entry.romm.as_ref().is_some_and(|r| !r.installed)
        || !matches!(entry.system.as_str(), "ps3" | "ps4")
    {
        return AchievementSignal::None;
    }
    let system = entry.system.clone();
    let path = entry.path.clone();
    let title = entry.title.clone();
    let files = irori_core::task::spawn_blocking(move || {
        local_trophies::watch_files_for_game(&system, &path, &title, &EmulatorRoots::current())
    })
    .await
    .unwrap_or_default();
    if files.is_empty() {
        AchievementSignal::None
    } else {
        AchievementSignal::Files(files)
    }
}

fn map_achievement_kind(raw: Option<&str>) -> Option<AchievementKind> {
    match raw.map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("progression") => Some(AchievementKind::Progression),
        Some(s) if s.eq_ignore_ascii_case("win_condition") => Some(AchievementKind::WinCondition),
        Some(s) if s.eq_ignore_ascii_case("missable") => Some(AchievementKind::Missable),
        _ => None,
    }
}

/// Achievements of a progress answer, with rarity from the share of the
/// game's players who unlocked each.
pub(crate) fn map_progress(p: &GameProgress) -> Vec<Achievement> {
    p.achievements
        .iter()
        .map(|a| Achievement {
            id: a.id.to_string(),
            key: a.id.to_string(),
            visible: true,
            name: a.title.clone(),
            description: a.description.clone(),
            image_unlocked: badge_url(&a.badge_name),
            image_locked: locked_badge_url(&a.badge_name),
            rarity: if p.num_distinct_players > 0 {
                (a.num_awarded as f64 / p.num_distinct_players as f64 * 100.0).min(100.0) as f32
            } else {
                0.0
            },
            unlocked_at: a.date_earned.as_deref().and_then(rfc3339),
            hardcore_unlocked_at: a.date_earned_hardcore.as_deref().and_then(rfc3339),
            points: a.points.min(u32::MAX as u64) as u32,
            kind: map_achievement_kind(a.kind.as_deref()),
            true_points: a.true_ratio.min(u32::MAX as u64) as u32,
            source: Some(AchievementSource::RetroAchievements),
            ..Default::default()
        })
        .collect()
}

/// What signing one emulator in did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulatorSignIn {
    pub engine: String,
    /// The emulator's name.
    pub name: String,
    pub result: std::result::Result<cheevos::Outcome, String>,
}

/// Sign every installed emulator that supports RetroAchievements in to
/// `username`'s account: `password` is exchanged once for the emulators'
/// token and not kept. Emulators that aren't installed are left out.
pub async fn sign_in_emulators(
    username: &str,
    password: &str,
    hardcore: bool,
) -> Result<Vec<EmulatorSignIn>> {
    sign_in_emulators_with_options(
        username,
        password,
        hardcore,
        cheevos::SignInOptions::default(),
    )
    .await
}

/// Like [`sign_in_emulators`], passing [`cheevos::SignInOptions`] (such as
/// suppressing emulator-native RetroAchievements OSD popups).
pub async fn sign_in_emulators_with_options(
    username: &str,
    password: &str,
    hardcore: bool,
    options: cheevos::SignInOptions,
) -> Result<Vec<EmulatorSignIn>> {
    sign_in_emulators_at(Endpoints::default(), username, password, hardcore, options).await
}

pub(crate) async fn sign_in_emulators_at(
    endpoints: Endpoints,
    username: &str,
    password: &str,
    hardcore: bool,
    options: cheevos::SignInOptions,
) -> Result<Vec<EmulatorSignIn>> {
    let login = Client::with_endpoints(endpoints)?
        .connect_login(username, password)
        .await?;
    let login = cheevos::Login {
        username: login.user,
        token: login.token,
        hardcore,
    };
    irori_core::task::spawn_blocking(move || {
        let state = irori_engines::state::load();
        let roots = cheevos::Roots::current();
        cheevos::SUPPORTED
            .iter()
            .filter_map(|id| {
                let manifest = irori_engines::engine(id)?;
                let installs = irori_engines::discovery::find(&manifest, &state);
                let install = irori_engines::launch::resolve(
                    &manifest,
                    &installs,
                    None,
                    state.preferred.get(*id).map(String::as_str),
                )
                .ok()?;
                Some(EmulatorSignIn {
                    engine: id.to_string(),
                    name: manifest.name.clone(),
                    result: cheevos::sign_in_with_options(id, install, &login, &options, &roots)
                        .map_err(|e| format!("{e:#}")),
                })
            })
            .collect()
    })
    .await
    .context("signing emulators in stopped")
}

/// Compute a RetroAchievements hash for `file`, using Irori's CHD v5 reader
/// for `.chd` (or `.m3u` playlists whose first disc is a `.chd`) and falling
/// back to [`hash::hash_file`] for uncompressed ROMs and disc images.
fn hash_game_file(method: hash::Method, file: &Path) -> Result<String> {
    if method.is_disc()
        && let Some(chd_path) = resolve_chd_disc(file)
    {
        struct ChdSource(irori_engines::chd::ChdDisc);
        impl hash::SectorSource for ChdSource {
            fn sector(&mut self, lba: u32) -> Result<[u8; hash::SECTOR]> {
                self.0.sector(lba)
            }
        }
        let disc = irori_engines::chd::ChdDisc::open(&chd_path)?;
        let mut track = hash::Track::from_source(Box::new(ChdSource(disc)));
        return hash::hash_disc(method, &mut track);
    }
    hash::hash_file(method, file)
}

fn resolve_chd_disc(path: &Path) -> Option<PathBuf> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "chd" => Some(path.to_path_buf()),
        "m3u" => {
            let text = std::fs::read_to_string(path).ok()?;
            let first = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with('#'))?;
            let target = path.parent().unwrap_or(Path::new("")).join(first);
            target
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("chd"))
                .then_some(target)
        }
        _ => None,
    }
}

pub(crate) mod batch;

#[cfg(test)]
mod tests;
