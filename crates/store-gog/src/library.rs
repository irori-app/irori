//! Catalogue: Galaxy library + GamesDB (with ETag cache and certificates),
//! product API fallback, and the mapping to [`GameInfo`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result};
use futures::StreamExt as _;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::Instant;

use irori_core::{
    CloudSaveLocation, DlcInfo, Event, GameInfo, InstallPlatform, InstalledInfo, Runner,
    json_store, util,
};

use crate::GogStore;
use crate::api::{
    self, GamesDb, GamesDbImage, GamesDbNamed, GamesDbRelease, LocalizedText, id_string,
};

/// App name of the Galaxy common redistributables pseudo game.
pub const REDIST_APP: &str = "gog-redist";
/// GamesDB answers are reused without a request for this long.
const GAMESDB_FRESH_SECS: u64 = 6 * 3600;
const GAMESDB_RETRIES: u32 = 5;
/// First pause after a rate limited GamesDB request; doubles per attempt.
const GAMESDB_BACKOFF: Duration = Duration::from_secs(5);
const GAMESDB_MAX_PAUSE: Duration = Duration::from_secs(60);
const CONCURRENCY: usize = 8;

/// `{formatter}`/`{ext}` template of a GamesDB image.
fn image(v: Option<&GamesDbImage>, ext: &str) -> Option<String> {
    let f = v?.url_format.as_deref()?;
    (!f.is_empty()).then(|| f.replace("{formatter}", "").replace("{ext}", ext))
}

fn localized(v: Option<&LocalizedText>) -> Option<String> {
    let v = v?;
    v.star
        .as_deref()
        .or(v.en_us.as_deref())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn names(list: &[GamesDbNamed]) -> Option<String> {
    let items: Vec<&str> = list.iter().filter_map(|d| d.name.as_deref()).collect();
    (!items.is_empty()).then(|| items.join(", "))
}

/// A GamesDB release mapped to a library entry.
#[derive(Debug, Clone)]
pub struct MappedRelease {
    pub info: GameInfo,
    /// GamesDB release id of this entry.
    pub release_id: String,
    /// Release id of the base game (DLCs only).
    pub parent_release_id: Option<String>,
}

/// GamesDB's `aggregated_rating` (a float, 0–100) as a whole score.
fn rating(score: Option<f64>) -> Option<u8> {
    let score = score?;
    (score > 0.0).then(|| score.round().clamp(0.0, 100.0) as u8)
}

/// Map a GamesDB `external_releases` record. `None` for types that are not
/// shown (packs, hidden games).
pub fn gamesdb_to_game_info(v: &GamesDbRelease) -> Option<MappedRelease> {
    let game = v.game.as_ref()?;
    let kind = game.kind.as_deref().or(v.kind.as_deref()).unwrap_or("");
    let is_dlc = kind == "dlc";
    if !(is_dlc || matches!(kind, "game" | "mod") && game.visible_in_library) {
        return None;
    }
    let app_name = v
        .external_id
        .as_deref()
        // Ids name files and folders; GOG's are numbers.
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric()))?
        .to_string();
    let title = localized(v.title.as_ref())
        .or_else(|| localized(game.title.as_ref()))
        .unwrap_or_default();
    let slugs: Vec<&str> = v
        .supported_operating_systems
        .iter()
        .filter_map(|o| o.slug.as_deref())
        .collect();
    let mut platforms = Vec::new();
    for (slug, p) in [
        ("windows", InstallPlatform::Windows),
        ("linux", InstallPlatform::Linux),
        ("osx", InstallPlatform::Mac),
    ] {
        if slugs.contains(&slug) {
            platforms.push(p);
        }
    }
    let background = image(game.background.as_ref(), "webp");
    let landscape = image(game.logo.as_ref(), "jpg")
        .or_else(|| image(game.horizontal_artwork.as_ref(), "jpg"))
        .or_else(|| background.clone());
    let cover = image(game.vertical_cover.as_ref(), "jpg")
        .or_else(|| image(game.cover.as_ref(), "jpg"))
        .or_else(|| landscape.clone());
    let genres: Vec<String> = game
        .genres
        .iter()
        .filter_map(|g| localized(g.name.as_ref()))
        .collect();
    let description = localized(v.summary.as_ref()).or_else(|| localized(game.summary.as_ref()));
    let release_date = v
        .first_release_date
        .as_deref()
        .or(game.first_release_date.as_deref())
        .map(|s| s.chars().take(10).collect());
    let info = GameInfo {
        runner: Some(Runner::Gog),
        app_name,
        title,
        developer: names(&game.developers),
        publisher: names(&game.publishers),
        description,
        art_cover: cover,
        art_square: landscape,
        art_background: background,
        art_icon: image(game.square_icon.as_ref().or(game.icon.as_ref()), "jpg"),
        installable: true,
        can_run_offline: true,
        is_linux_native: slugs.contains(&"linux"),
        is_mac_native: slugs.contains(&"osx"),
        platforms,
        is_dlc,
        genres,
        release_date,
        rating: rating(game.aggregated_rating),
        ..Default::default()
    };
    Some(MappedRelease {
        info: info.finalize(),
        release_id: v.id.clone().unwrap_or_default(),
        parent_release_id: v.parent_id.clone().filter(|s| !s.is_empty()),
    })
}

fn normalize_url(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?;
    if s.is_empty() {
        None
    } else if let Some(rest) = s.strip_prefix("//") {
        Some(format!("https://{rest}"))
    } else {
        Some(s.to_string())
    }
}

/// Map a product API answer (fallback when GamesDB is unavailable).
pub fn product_to_game_info(p: &Value, app_name: &str) -> GameInfo {
    let images = p.get("images");
    let img = |k: &str| normalize_url(images.and_then(|i| i.get(k)));
    let cover = img("logo").or_else(|| img("icon"));
    let square = img("icon")
        .or_else(|| img("sidebarIcon"))
        .or_else(|| img("logo"))
        .or_else(|| cover.clone());
    let desc = p.get("description");
    let full = desc
        .and_then(|d| d.get("full"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let lead = desc
        .and_then(|d| d.get("lead"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let compat = p.get("content_system_compatibility");
    let flag = |k: &str| {
        compat
            .and_then(|c| c.get(k))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let mut platforms = Vec::new();
    for (k, pl) in [
        ("windows", InstallPlatform::Windows),
        ("linux", InstallPlatform::Linux),
        ("osx", InstallPlatform::Mac),
    ] {
        if flag(k) {
            platforms.push(pl);
        }
    }
    let description = full.or(lead).map(str::to_string);
    GameInfo {
        runner: Some(Runner::Gog),
        app_name: app_name.to_string(),
        title: p
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string(),
        description,
        art_cover: cover,
        art_square: square,
        art_logo: img("logo"),
        art_background: img("background"),
        art_icon: img("icon"),
        installable: p
            .get("is_installable")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        can_run_offline: true,
        is_mac_native: flag("osx"),
        is_linux_native: flag("linux"),
        platforms,
        is_dlc: p.get("game_type").and_then(Value::as_str).unwrap_or("game") != "game",
        store_url: p
            .pointer("/links/product_card")
            .and_then(Value::as_str)
            .map(str::to_string),
        ..Default::default()
    }
    .finalize()
}

/// The pseudo game that owns the Galaxy redistributables. Hidden (DLC flag).
pub fn redist_game_info(redist_dir: &Path) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Gog),
        app_name: REDIST_APP.into(),
        title: "Galaxy Common Redistributables".into(),
        art_cover: Some("https://images.gog-statics.com/516af877f6a03199526d1ce5a76358b8f85f6b828764cf46c820f77ae8832fc5.jpg".into()),
        can_run_offline: true,
        installable: true,
        is_installed: true,
        is_dlc: true,
        install: Some(InstalledInfo {
            install_path: redist_dir.to_string_lossy().into_owned(),
            is_dlc: true,
            ..Default::default()
        }),
        ..Default::default()
    }
    .finalize()
}

/// Attach owned DLCs to their base games (by GamesDB parent release id).
pub fn link_dlcs(entries: &mut [MappedRelease]) {
    let mut by_release: HashMap<String, usize> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        if !e.info.is_dlc && !e.release_id.is_empty() {
            by_release.insert(e.release_id.clone(), i);
        }
    }
    let mut attach: Vec<(usize, DlcInfo)> = Vec::new();
    for e in entries.iter().filter(|e| e.info.is_dlc) {
        if let Some(&base) = e.parent_release_id.as_ref().and_then(|p| by_release.get(p)) {
            attach.push((
                base,
                DlcInfo {
                    app_name: e.info.app_name.clone(),
                    title: e.info.title.clone(),
                    is_installed: false,
                    owned: true,
                },
            ));
        }
    }
    for (base, dlc) in attach {
        let dlcs = &mut entries[base].info.dlcs;
        if !dlcs.iter().any(|d| d.app_name == dlc.app_name) {
            dlcs.push(dlc);
        }
    }
    for e in entries.iter_mut() {
        if e.info.dlcs.len() > 1 {
            irori_core::util::sort_by(&mut e.info.dlcs, |a, b| a.app_name.cmp(&b.app_name));
        }
    }
}

/// Keep the previous entries of owned releases whose metadata couldn't be
/// read this time (`failed`), so a passing GamesDB or product API outage
/// doesn't drop a game, installed or not, from the library. A kept DLC stays
/// listed under its base game.
fn keep_failed(
    catalogue: &mut HashMap<String, Arc<GameInfo>>,
    previous: &HashMap<String, Arc<GameInfo>>,
    failed: &[String],
) {
    for id in failed {
        let Some(old) = previous.get(id) else {
            continue;
        };
        if catalogue.contains_key(id) {
            continue;
        }
        tracing::warn!("keeping the last known GOG metadata of {id}");
        let kept = if old.dlcs.len() > 1 && !old.dlcs.is_sorted_by_key(|d| d.app_name.as_str()) {
            let mut canonical = (**old).clone();
            irori_core::util::sort_by(&mut canonical.dlcs, |a, b| a.app_name.cmp(&b.app_name));
            Arc::new(canonical)
        } else {
            old.clone()
        };
        catalogue.insert(id.clone(), kept);
        if !old.is_dlc {
            continue;
        }
        let Some(base) = previous
            .values()
            .find(|b| b.dlcs.iter().any(|d| &d.app_name == id))
        else {
            continue;
        };
        if let Some(new_base) = catalogue.get_mut(&base.app_name)
            && !new_base.dlcs.iter().any(|d| &d.app_name == id)
            && let Some(dlc) = base.dlcs.iter().find(|d| &d.app_name == id)
        {
            let dlcs = &mut Arc::make_mut(new_base).dlcs;
            dlcs.push(dlc.clone());
            irori_core::util::sort_by(dlcs, |a, b| a.app_name.cmp(&b.app_name));
        }
    }
}

/// One cached GamesDB answer.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct CachedGamesDb {
    etag: Option<String>,
    fetched_at: u64,
    data: Option<GamesDbRelease>,
}

fn gamesdb_cache_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{}.json", irori_core::paths::sanitize(id)))
}

/// What looking up one owned release found.
#[derive(Debug)]
enum Lookup {
    Found(Box<MappedRelease>),
    /// GOG has nothing to list for it (no entry, or a hidden one).
    Gone,
    /// Every source failed and nothing was cached: the game is still owned,
    /// so the library keeps what it had for it.
    Failed,
}

/// GamesDB's rate limit and failure counts, shared by one refresh's lookups.
#[derive(Debug, Default)]
struct Throttle {
    /// No request is sent before this.
    pause_until: Mutex<Option<Instant>>,
    /// A lookup stayed rate limited through all its retries: until a request
    /// gets through again, the others try once and don't wait.
    exhausted: AtomicBool,
    failed: AtomicUsize,
    rate_limited: AtomicUsize,
    cached: AtomicUsize,
    product: AtomicUsize,
}

impl Throttle {
    /// Hold every lookup back after a 429 on a lookup's `attempt` (from 0).
    fn pause(&self, attempt: u32, retry_after: Option<Duration>) {
        let pause = retry_after
            .unwrap_or_else(|| GAMESDB_BACKOFF * 2u32.saturating_pow(attempt))
            .min(GAMESDB_MAX_PAUSE);
        let until = Instant::now() + pause;
        let mut current = self.pause_until.lock();
        *current = (*current).max(Some(until));
    }

    async fn wait(&self) {
        loop {
            let until = *self.pause_until.lock();
            match until {
                Some(t) if t > Instant::now() && !self.exhausted.load(Ordering::Relaxed) => {
                    tokio::time::sleep_until(t).await;
                }
                _ => return,
            }
        }
    }

    /// One line for everything that went wrong, instead of one per request.
    fn report(&self, total: usize) {
        let failed = self.failed.load(Ordering::Relaxed);
        if failed == 0 {
            return;
        }
        tracing::warn!(
            "GamesDB: {failed} of {total} GOG lookups failed ({} rate limited); \
             {} use the last answer, {} the product API",
            self.rate_limited.load(Ordering::Relaxed),
            self.cached.load(Ordering::Relaxed),
            self.product.load(Ordering::Relaxed),
        );
    }
}

/// What every lookup of one refresh shares.
struct LookupContext {
    cache_dir: PathBuf,
    token: String,
    locale: String,
    full: bool,
    throttle: Throttle,
}

/// Look up one release: cached GamesDB, conditional request with retries,
/// then the product API.
async fn fetch_release(item: api::GalaxyItem, ctx: Arc<LookupContext>) -> Lookup {
    let id = id_string(&item.external_id);
    if id.is_empty() {
        return Lookup::Gone;
    }
    let mut failed = false;
    let found = lookup_release(&id, item, &ctx, &mut failed).await;
    match found {
        Some(m) => Lookup::Found(Box::new(m)),
        None if failed => Lookup::Failed,
        None => Lookup::Gone,
    }
}

/// [`fetch_release`]'s sources; sets `failed` when the last of them could not
/// be reached and nothing was cached.
async fn lookup_release(
    id: &str,
    item: api::GalaxyItem,
    ctx: &LookupContext,
    failed: &mut bool,
) -> Option<MappedRelease> {
    let id = id.to_string();
    let throttle = &ctx.throttle;
    let file = gamesdb_cache_file(&ctx.cache_dir, &id);
    let cached: Option<CachedGamesDb> = {
        let f = file.clone();
        irori_core::task::spawn_blocking(move || json_store::read(&f).ok().flatten())
            .await
            .ok()
            .flatten()
    };
    let now = util::unix_now();
    if let Some(c) = &cached
        && !ctx.full
        && now.saturating_sub(c.fetched_at) < GAMESDB_FRESH_SECS
        && let Some(data) = &c.data
    {
        return gamesdb_to_game_info(data);
    }
    let etag = cached.as_ref().and_then(|c| c.etag.clone());
    let mut unavailable = true;
    let mut rate_limited = false;
    for attempt in 0..GAMESDB_RETRIES {
        throttle.wait().await;
        let answer = api::gamesdb(
            &id,
            item.certificate.as_deref(),
            Some(&ctx.token),
            etag.as_deref(),
        )
        .await;
        if matches!(
            answer,
            Ok(GamesDb::NotModified | GamesDb::NotFound | GamesDb::Data { .. })
        ) {
            throttle.exhausted.store(false, Ordering::Relaxed);
        }
        match answer {
            Ok(GamesDb::NotModified) => {
                if let Some(mut c) = cached {
                    c.fetched_at = now;
                    let mapped = c.data.as_ref().and_then(gamesdb_to_game_info);
                    let _ = irori_core::task::spawn_blocking(move || json_store::write(&file, &c))
                        .await;
                    return mapped;
                }
                break;
            }
            Ok(GamesDb::NotFound) => break,
            Ok(GamesDb::Data { release, etag }) => {
                let mapped = gamesdb_to_game_info(&release);
                let c = CachedGamesDb {
                    etag,
                    fetched_at: now,
                    data: Some(*release),
                };
                let _ =
                    irori_core::task::spawn_blocking(move || json_store::write(&file, &c)).await;
                if mapped.is_some() {
                    return mapped;
                }
                unavailable = false;
                break;
            }
            Ok(GamesDb::RateLimited(retry_after)) => {
                rate_limited = true;
                tracing::debug!(
                    "GamesDB lookup of {id} rate limited (attempt {})",
                    attempt + 1
                );
                if throttle.exhausted.load(Ordering::Relaxed) {
                    break;
                }
                if attempt + 1 < GAMESDB_RETRIES {
                    throttle.pause(attempt, retry_after);
                } else {
                    throttle.exhausted.store(true, Ordering::Relaxed);
                }
            }
            Err(e) => {
                rate_limited = false;
                tracing::debug!(
                    "GamesDB lookup of {id} failed (attempt {}): {e:#}",
                    attempt + 1
                );
                if attempt + 1 < GAMESDB_RETRIES {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    }
    if !unavailable {
        return None;
    }
    throttle.failed.fetch_add(1, Ordering::Relaxed);
    if rate_limited {
        throttle.rate_limited.fetch_add(1, Ordering::Relaxed);
    }
    // GamesDB couldn't be reached: its last answer, though old, still names
    // the release and links a DLC to its game, which the product API can't.
    // It also stands when it says the entry is hidden; the product API knows
    // nothing of that and would list it.
    if let Some(stale) = cached_release(cached.as_ref()) {
        tracing::debug!("using the last GamesDB answer for GOG game {id}");
        throttle.cached.fetch_add(1, Ordering::Relaxed);
        return stale;
    }
    let product = api::product(&id, &["description"], &ctx.locale, Some(&ctx.token)).await;
    let (found, unreachable) = product_release(&id, product);
    if found.is_some() {
        throttle.product.fetch_add(1, Ordering::Relaxed);
    }
    *failed = unreachable;
    found
}

/// What the last GamesDB answer says, when there is one: `Some(None)` for an
/// entry that is not listed.
fn cached_release(cached: Option<&CachedGamesDb>) -> Option<Option<MappedRelease>> {
    cached
        .and_then(|c| c.data.as_ref())
        .map(gamesdb_to_game_info)
}

/// The entry the product API's answer gives, and whether the API couldn't
/// be read (the game is then still owned: see [`Lookup::Failed`]).
fn product_release(id: &str, product: Result<Option<Value>>) -> (Option<MappedRelease>, bool) {
    match product {
        Ok(Some(p)) => {
            tracing::debug!("using product API metadata for GOG game {id}");
            let release = MappedRelease {
                info: product_to_game_info(&p, id),
                release_id: String::new(),
                parent_release_id: None,
            };
            (Some(release), false)
        }
        Ok(None) => (None, false),
        Err(e) => {
            tracing::error!("no metadata for GOG game {id}: {e:#}");
            (None, true)
        }
    }
}

impl GogStore {
    /// Locale for GOG web APIs from the UI language.
    pub(crate) fn api_locale(&self) -> String {
        let lang = (self.settings)().ui_language.clone();
        if lang.is_empty() {
            "en-US".into()
        } else {
            lang
        }
    }

    /// Re-fetch the owned catalogue and publish it.
    pub(crate) async fn refresh_library(&self, full: bool) -> Result<()> {
        let _guard = self.refresh_lock.lock().await;
        if self.user_data().is_none() {
            return Ok(());
        }
        let creds = self.auth.credentials().await?;
        let items: Vec<api::GalaxyItem> = api::galaxy_library(&creds)
            .await?
            .into_iter()
            .filter(|i| i.platform_id == "gog")
            .collect();
        tracing::info!("GOG library: {} owned releases", items.len());
        let added: HashMap<String, String> = items
            .iter()
            .filter_map(|i| Some((api::id_string(&i.external_id), i.date_added()?)))
            .collect();
        // Games hidden on gog.com; when that cannot be read, the previous
        // answer stands.
        let hidden = match api::hidden_products(&creds).await {
            Ok(set) => Some(set),
            Err(e) => {
                tracing::warn!("GOG hidden games: {e:#}");
                None
            }
        };

        let cache_dir = self.paths.gamesdb_cache_dir();
        let locale = self.api_locale();
        let total = items.len();
        let ctx = Arc::new(LookupContext {
            cache_dir,
            token: creds.access_token.clone(),
            locale,
            full,
            throttle: Throttle::default(),
        });
        let lookups: Vec<(String, Lookup)> = futures::stream::iter(items)
            .map(|item| {
                let id = id_string(&item.external_id);
                let lookup = fetch_release(item, ctx.clone());
                async move { (id, lookup.await) }
            })
            .buffer_unordered(CONCURRENCY)
            .collect()
            .await;
        ctx.throttle.report(total);
        let mut entries = Vec::new();
        let mut failed = Vec::new();
        for (id, lookup) in lookups {
            match lookup {
                Lookup::Found(m) => entries.push(*m),
                Lookup::Failed => failed.push(id),
                Lookup::Gone => {}
            }
        }
        link_dlcs(&mut entries);

        let previous = self.state.read().owned_catalogue_snapshot();
        let mut seen = HashSet::new();
        let mut catalogue: HashMap<String, Arc<GameInfo>> = HashMap::new();
        for e in entries {
            let mut info = e.info;
            if !seen.insert(info.app_name.clone()) {
                continue;
            }
            info.date_added = added.get(&info.app_name).cloned();
            let old = previous.get(&info.app_name);
            info.store_hidden = match &hidden {
                Some(set) => set.contains(&info.app_name),
                None => old.is_some_and(|o| o.store_hidden),
            };
            if let Some(old) = old {
                info.folder_name = old.folder_name.clone();
                info.cloud_save_enabled = old.cloud_save_enabled;
                info.gog_save_locations = old.gog_save_locations.clone();
            }
            catalogue.insert(info.app_name.clone(), Arc::new(info));
        }
        keep_failed(&mut catalogue, &previous, &failed);

        self.update_cloud_save_locations(&mut catalogue).await;
        self.reconcile_installs().await;

        let new_hash = catalogue_digest(&catalogue);
        let prev_hash = self
            .state
            .read()
            .catalogue_hash
            .or_else(|| catalogue_digest(&previous));
        let changed = prev_hash != new_hash || new_hash.is_none();
        let cache_exists = tokio::fs::try_exists(self.paths.library_cache())
            .await
            .unwrap_or(false);
        if changed || !cache_exists {
            self.save_catalogue(&catalogue).await?;
        }
        if changed {
            {
                let mut st = self.state.write();
                let (view, synthetic) =
                    super::compose_view(&catalogue, &HashSet::new(), &st.installed, &self.paths);
                st.view = view;
                st.synthetic_installed = synthetic;
                st.catalogue_hash = new_hash;
            }
            self.bus.emit(Event::LibraryChanged(Runner::Gog));
        } else {
            self.state.write().catalogue_hash = new_hash;
        }
        Ok(())
    }

    /// Query remote-config for installed Windows/macOS games.
    async fn update_cloud_save_locations(&self, catalogue: &mut HashMap<String, Arc<GameInfo>>) {
        let installed: Vec<_> = self
            .state
            .read()
            .installed
            .values()
            .filter(|r| r.platform != InstallPlatform::Linux)
            .cloned()
            .collect();
        let results: Vec<(String, Result<Option<Vec<CloudSaveLocation>>>)> =
            futures::stream::iter(installed)
                .map(|rec| async move {
                    let locs = self.save_locations_for(&rec).await;
                    (rec.app_name, locs)
                })
                .buffer_unordered(CONCURRENCY)
                .collect()
                .await;
        for (app, locs) in results {
            let Some(entry) = catalogue.get_mut(&app) else {
                continue;
            };
            let mut info = (**entry).clone();
            match locs {
                Ok(Some(l)) => {
                    info.cloud_save_enabled = true;
                    info.gog_save_locations = l;
                }
                Ok(None) => {
                    info.cloud_save_enabled = false;
                    info.gog_save_locations.clear();
                }
                Err(e) => {
                    tracing::warn!("cloud save locations of {app}: {e:#}");
                    continue;
                }
            }
            *entry = Arc::new(info);
        }
    }

    async fn save_catalogue(&self, catalogue: &HashMap<String, Arc<GameInfo>>) -> Result<()> {
        let mut list: Vec<Arc<GameInfo>> = catalogue.values().cloned().collect();
        irori_core::util::sort_by(&mut list, |a, b| a.app_name.cmp(&b.app_name));
        let path = self.paths.library_cache();
        irori_core::task::spawn_blocking(move || json_store::write(&path, &list))
            .await
            .context("saving the GOG library")??;
        Ok(())
    }

    /// Persist the catalogue after a single entry changed (folder name, saves).
    pub(crate) async fn update_catalogue_entry(
        &self,
        app_name: &str,
        f: impl FnOnce(&mut GameInfo),
    ) {
        let catalogue = {
            let mut st = self.state.write();
            if !st.is_owned_in_catalogue(app_name) {
                return;
            }
            let Some(entry) = st.view.get(app_name) else {
                return;
            };
            let mut info = (**entry).clone();
            f(&mut info);
            st.view.insert(app_name.to_string(), Arc::new(info));
            let snapshot = st.owned_catalogue_snapshot();
            st.catalogue_hash = catalogue_digest(&snapshot);
            snapshot
        };
        if let Err(e) = self.save_catalogue(&catalogue).await {
            tracing::warn!("{e:#}");
        }
    }
}

/// Streaming SHA-256 digest of a sorted catalogue without allocating a full
/// serialized JSON buffer.
pub(crate) fn catalogue_digest(catalogue: &HashMap<String, Arc<GameInfo>>) -> Option<[u8; 32]> {
    use sha2::{Digest as _, Sha256};

    struct HashWriter(Sha256);

    impl std::io::Write for HashWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.update(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut list: Vec<&GameInfo> = catalogue.values().map(Arc::as_ref).collect();
    irori_core::util::sort_by(&mut list, |a, b| a.app_name.cmp(&b.app_name));
    let mut writer = HashWriter(Sha256::new());
    serde_json::to_writer(&mut writer, &list).ok()?;
    Some(writer.0.finalize().into())
}

#[cfg(test)]
mod tests;
