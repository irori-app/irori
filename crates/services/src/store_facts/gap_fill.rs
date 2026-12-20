//! Gap-fill persistence and standalone `MetadataFetcher` apply helpers for
//! [`StoreFactsService`](super::StoreFactsService).

use irori_core::{Event, ExtraInfo, GameId, GameInfo, MetadataEdit};

use super::{Learned, StoreFactsGuard, StoreFactsService};
use crate::Backend;

/// Payload committed by standalone `MetadataFetcher` in a single atomic call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchedApply {
    pub title: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Option<Vec<String>>,
    pub release_date: Option<String>,
    pub description: Option<String>,
    pub series: Option<String>,
    pub themes: Option<Vec<String>>,
    pub screenshots: Option<Vec<String>>,
    pub art_cover: Option<String>,
    pub art_square: Option<String>,
    pub art_wide: Option<String>,
    pub art_background: Option<String>,
    pub art_logo: Option<String>,
    pub art_icon: Option<String>,
    /// Silent source ID pins derived from the chosen candidate.
    pub steam_app_id: Option<u32>,
    pub igdb_id: Option<u64>,
    pub gamedb_id: Option<u64>,
    pub launchbox_id: Option<u32>,
    pub lutris_slug: Option<String>,
}

fn non_empty(s: Option<&str>) -> bool {
    s.is_some_and(|v| !v.trim().is_empty())
}

fn clean_opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

/// Whether `game` + `info` still lack core metadata or artwork, so keyless
/// fallback sources should be consulted. Complete games short-circuit with zero
/// extra network calls.
pub(crate) fn needs_fallback_metadata(
    game: &GameInfo,
    info: &ExtraInfo,
    enriched_release: Option<&str>,
) -> bool {
    let has_desc =
        non_empty(info.description.as_deref()) || non_empty(info.short_description.as_deref());
    let has_genres = !game.genres.is_empty() || !info.genres.is_empty();
    let has_dev = non_empty(game.developer.as_deref()) || !info.developers.is_empty();
    let has_art = (game.art_cover.is_some() || info.art_cover.is_some())
        && (game.art_background.is_some() || info.art_background.is_some());
    let has_release = non_empty(enriched_release)
        || non_empty(game.release_date.as_deref())
        || non_empty(info.release_date.as_deref());
    let has_screenshots = !info.screenshots.is_empty();
    !(has_desc && has_genres && has_dev && has_art && has_release && has_screenshots)
}

/// Whether `game` + `info` still lack fields that Lutris can actually supply
/// (description, genres, release date, cover, or background).
pub(crate) fn needs_lutris_metadata(
    game: &GameInfo,
    info: &ExtraInfo,
    enriched_release: Option<&str>,
) -> bool {
    let has_desc =
        non_empty(info.description.as_deref()) || non_empty(info.short_description.as_deref());
    let has_genres = !game.genres.is_empty() || !info.genres.is_empty();
    let has_art = (game.art_cover.is_some() || info.art_cover.is_some())
        && (game.art_background.is_some() || info.art_background.is_some());
    let has_release = non_empty(enriched_release)
        || non_empty(game.release_date.as_deref())
        || non_empty(info.release_date.as_deref());
    !(has_desc && has_genres && has_art && has_release)
}

impl Learned {
    pub(super) fn would_fill_gaps(&self, game: &GameInfo) -> bool {
        (game.art_cover.is_none() && self.art_cover.is_some())
            || (game.art_square.is_none() && self.art_square.is_some())
            || (game.art_wide.is_none() && self.art_wide.is_some())
            || (game.art_background.is_none() && self.art_background.is_some())
            || (game.art_logo.is_none() && self.art_logo.is_some())
            || (!non_empty(game.developer.as_deref()) && non_empty(self.developer.as_deref()))
            || (!non_empty(game.publisher.as_deref()) && non_empty(self.publisher.as_deref()))
            || (game.genres.is_empty() && !self.genres.is_empty())
    }

    /// Fill only empty slots on `game`. Never overwrites store values.
    pub(super) fn apply_gaps(&self, game: &mut GameInfo) {
        if game.art_cover.is_none()
            && let Some(ref v) = self.art_cover
        {
            game.art_cover = Some(v.clone());
        }
        if game.art_square.is_none()
            && let Some(ref v) = self.art_square
        {
            game.art_square = Some(v.clone());
        }
        if game.art_wide.is_none()
            && let Some(ref v) = self.art_wide
        {
            game.art_wide = Some(v.clone());
        }
        if game.art_background.is_none()
            && let Some(ref v) = self.art_background
        {
            game.art_background = Some(v.clone());
        }
        if game.art_logo.is_none()
            && let Some(ref v) = self.art_logo
        {
            game.art_logo = Some(v.clone());
        }
        if !non_empty(game.developer.as_deref())
            && let Some(ref v) = self.developer
            && !v.trim().is_empty()
        {
            game.developer = Some(v.clone());
        }
        if !non_empty(game.publisher.as_deref())
            && let Some(ref v) = self.publisher
            && !v.trim().is_empty()
        {
            game.publisher = Some(v.clone());
        }
        if game.genres.is_empty() && !self.genres.is_empty() {
            game.genres = self.genres.clone();
        }
    }

    pub(super) fn update_gaps_from_extra(&mut self, info: &ExtraInfo) {
        if let Some(ref v) = info.art_cover {
            self.art_cover = Some(v.clone());
        }
        if let Some(ref v) = info.art_square {
            self.art_square = Some(v.clone());
        }
        if let Some(ref v) = info.art_wide {
            self.art_wide = Some(v.clone());
        }
        if let Some(ref v) = info.art_background {
            self.art_background = Some(v.clone());
        }
        if let Some(ref v) = info.art_logo {
            self.art_logo = Some(v.clone());
        }
        if !info.developers.is_empty() {
            self.developer = Some(info.developers.join(", "));
        }
        if !info.publishers.is_empty() {
            self.publisher = Some(info.publishers.join(", "));
        }
        if (!self.user_applied || self.release_date.is_none())
            && let Some(v) = clean_opt(info.release_date.as_deref())
        {
            self.release_date = Some(v);
        }
        if (!self.user_applied || self.series.is_none())
            && let Some(v) = clean_opt(info.series.as_deref())
        {
            self.series = Some(v);
        }
        if (!self.user_applied || self.description.is_none())
            && let Some(v) = clean_opt(
                info.description
                    .as_deref()
                    .or(info.short_description.as_deref()),
            )
        {
            self.description = Some(v);
        }
        if !info.genres.is_empty() {
            self.genres = info.genres.clone();
        }
        if (!self.user_applied || self.themes.is_empty()) && !info.themes.is_empty() {
            self.themes = info.themes.clone();
        }
        if (!self.user_applied || self.screenshots.is_empty()) && !info.screenshots.is_empty() {
            self.screenshots = info.screenshots.clone();
        }
    }
}

impl StoreFactsGuard<'_> {
    /// Whether learned gap-fill fields would populate at least one empty field
    /// on `game` (before `FieldRules` and `GameOverrides`).
    pub(crate) fn would_fill_gaps(&self, key: &str, game: &GameInfo) -> bool {
        self.0.get(key).is_some_and(|l| l.would_fill_gaps(game))
    }

    /// Populate empty `GameInfo` fields from learned gap-fill values.
    pub(crate) fn apply_gaps(&self, key: &str, game: &mut GameInfo) {
        if let Some(learned) = self.0.get(key) {
            learned.apply_gaps(game);
        }
    }
}

impl StoreFactsService {
    /// Apply user-chosen metadata (`Download metadata` / `Fix match`) before
    /// unpinned auto-fallbacks run so user picks survive subsequent page loads.
    pub(crate) fn fill_user_applied_gaps(&self, key: &str, info: &mut ExtraInfo) {
        let known = self.known.read();
        let Some(learned) = known.get(key).filter(|l| l.user_applied) else {
            return;
        };
        if let Some(ref d) = learned.description {
            info.description = Some(d.clone());
        }
        if let Some(ref d) = learned.release_date {
            info.release_date = Some(d.clone());
        }
        if let Some(ref s) = learned.series {
            info.series = Some(s.clone());
        }
        if !learned.themes.is_empty() {
            info.themes = learned.themes.clone();
        }
        if !learned.screenshots.is_empty() {
            info.screenshots = learned.screenshots.clone();
        }
    }

    /// Clear the `user_applied` lock on explicit `Refresh details` so fresh
    /// upstream metadata can replace previously applied values.
    pub(crate) fn clear_user_applied(&self, key: &str) {
        if self.known.read().get(key).is_none_or(|l| !l.user_applied) {
            return;
        }
        self.learn(key.to_owned(), |l| {
            l.user_applied = false;
        });
    }

    /// Whether `StoreFacts` already has `(series, themes)` for `key`.
    pub(crate) fn has_series_and_themes(&self, key: &str) -> (bool, bool) {
        let known = self.known.read();
        known
            .get(key)
            .map(|l| (non_empty(l.series.as_deref()), !l.themes.is_empty()))
            .unwrap_or((false, false))
    }

    /// Seed empty `ExtraInfo` fields from previously learned `StoreFacts`
    /// (such as descriptions, series, themes, and screenshots applied via
    /// standalone `MetadataFetcher`).
    pub(crate) fn fill_extra_gaps(&self, key: &str, info: &mut ExtraInfo) {
        let known = self.known.read();
        let Some(learned) = known.get(key) else {
            return;
        };
        if !non_empty(info.description.as_deref())
            && !non_empty(info.short_description.as_deref())
            && let Some(ref d) = learned.description
        {
            info.description = Some(d.clone());
        }
        if !non_empty(info.release_date.as_deref())
            && let Some(ref d) = learned.release_date
        {
            info.release_date = Some(d.clone());
        }
        if !non_empty(info.series.as_deref())
            && let Some(ref s) = learned.series
        {
            info.series = Some(s.clone());
        }
        if info.themes.is_empty() && !learned.themes.is_empty() {
            info.themes = learned.themes.clone();
        }
        if info.genres.is_empty() && !learned.genres.is_empty() {
            info.genres = learned.genres.clone();
        }
        if info.screenshots.is_empty() && !learned.screenshots.is_empty() {
            info.screenshots = learned.screenshots.clone();
        }
        if info.art_cover.is_none() {
            info.art_cover = learned.art_cover.clone();
        }
        if info.art_square.is_none() {
            info.art_square = learned.art_square.clone();
        }
        if info.art_wide.is_none() {
            info.art_wide = learned.art_wide.clone();
        }
        if info.art_background.is_none() {
            info.art_background = learned.art_background.clone();
        }
        if info.art_logo.is_none() {
            info.art_logo = learned.art_logo.clone();
        }
    }

    pub(super) fn learn_fetched(&self, key: String, payload: &FetchedApply) -> bool {
        let release_date = clean_opt(payload.release_date.as_deref());
        let description = clean_opt(payload.description.as_deref());
        let series = clean_opt(payload.series.as_deref());
        let themes = payload
            .themes
            .as_ref()
            .map(|t| {
                t.iter()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .filter(|t| !t.is_empty());
        let screenshots = payload
            .screenshots
            .as_ref()
            .map(|s| {
                s.iter()
                    .map(|u| u.trim().to_owned())
                    .filter(|u| !u.is_empty())
                    .collect::<Vec<_>>()
            })
            .filter(|s| !s.is_empty());
        if release_date.is_none()
            && description.is_none()
            && series.is_none()
            && themes.is_none()
            && screenshots.is_none()
        {
            return false;
        }
        self.learn(key, |l| {
            l.user_applied = true;
            if let Some(d) = release_date {
                l.release_date = Some(d);
            }
            if let Some(d) = description {
                l.description = Some(d);
            }
            if let Some(s) = series {
                l.series = Some(s);
            }
            if let Some(t) = themes {
                l.themes = t;
            }
            if let Some(s) = screenshots {
                l.screenshots = s;
            }
        })
    }
}

impl Backend {
    /// Whether `StoreFacts` already holds `(series, themes)` for `id`.
    pub fn learned_series_and_themes(&self, id: &GameId) -> (bool, bool) {
        self.store_facts.has_series_and_themes(&id.key())
    }

    /// Atomically commit fields selected in `MetadataFetcher`:
    /// persists `GameOverrides` (title, artwork, developer, publisher, genres),
    /// `StoreFacts` (release date, description, series, themes, screenshots),
    /// replaces conflicting source pins when a structured source is pinned,
    /// forgets stale provider caches, rebuilds the library, and emits
    /// `Event::GameChanged`.
    pub async fn apply_fetched_metadata(&self, id: &GameId, payload: FetchedApply) {
        let b = self.clone();
        let id_owned = id.clone();
        let commit = irori_core::task::spawn_blocking(move || {
            b.commit_fetched_metadata(&id_owned, payload);
        })
        .await;
        if let Err(e) = commit {
            tracing::warn!("committing fetched metadata stopped: {e}");
        }
        if let Some(game) = self.library().get(id).cloned() {
            self.forget_metadata_caches(&game).await;
        }
        self.rebuild_library();
        self.bus.emit(Event::GameChanged(id.clone()));
    }

    fn commit_fetched_metadata(&self, id: &GameId, payload: FetchedApply) {
        let has_display_override = payload.title.is_some()
            || payload.art_cover.is_some()
            || payload.art_square.is_some()
            || payload.art_wide.is_some()
            || payload.art_background.is_some()
            || payload.art_logo.is_some()
            || payload.art_icon.is_some();

        if has_display_override {
            let mut overrides = self
                .userdata
                .snapshot()
                .overrides
                .get(&id.key())
                .cloned()
                .unwrap_or_default();
            if let Some(v) = clean_opt(payload.title.as_deref()) {
                overrides.title = Some(v);
            }
            if let Some(v) = clean_opt(payload.art_cover.as_deref()) {
                overrides.art_cover = Some(v);
            }
            if let Some(v) = clean_opt(payload.art_square.as_deref()) {
                overrides.art_square = Some(v);
            }
            if let Some(v) = clean_opt(payload.art_wide.as_deref()) {
                overrides.art_wide = Some(v);
            }
            if let Some(v) = clean_opt(payload.art_background.as_deref()) {
                overrides.art_background = Some(v);
            }
            if let Some(v) = clean_opt(payload.art_logo.as_deref()) {
                overrides.art_logo = Some(v);
            }
            if let Some(v) = clean_opt(payload.art_icon.as_deref()) {
                overrides.art_icon = Some(v);
            }
            self.userdata.set_overrides(id, overrides);
        }

        let meta_edit = MetadataEdit {
            developer: payload.developer.as_ref().map(|d| clean_opt(Some(d))),
            publisher: payload.publisher.as_ref().map(|p| clean_opt(Some(p))),
            genres: payload.genres.as_ref().map(|g| Some(g.clone())),
        };
        if !meta_edit.is_empty() {
            self.userdata
                .set_metadata(std::slice::from_ref(id), &meta_edit);
        }

        self.store_facts.learn_fetched(id.key(), &payload);

        let lutris_slug = clean_opt(payload.lutris_slug.as_deref());
        let has_structured_pin = payload.steam_app_id.is_some()
            || payload.igdb_id.is_some()
            || payload.gamedb_id.is_some()
            || payload.launchbox_id.is_some()
            || lutris_slug.is_some();

        if has_structured_pin {
            // Replace conflicting fallback pins as a unit so an old wrong match
            // cannot shadow the newly chosen source on the next extra_info load.
            self.set_igdb_match(id, payload.igdb_id.map(|v| v.to_string()));
            self.set_gamedb_match(id, payload.gamedb_id.map(|v| v.to_string()));
            self.set_launchbox_match(id, payload.launchbox_id.map(|v| v.to_string()));
            self.set_lutris_match(id, lutris_slug);
            if let Some(app_id) = payload.steam_app_id {
                self.set_steam_link(id, Some(app_id.to_string()));
            }
        }
    }
}
