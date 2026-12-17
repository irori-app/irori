//! "Surprise me" shuffle showcase modal: cycles covers from the current library
//! selection, decelerating smoothly onto the game picked by
//! `random::pick_for_shuffle`, then showcases its art, thematic kicker, rating,
//! tags, synopsis and cached Linux/Deck badge with Play/Install, Shuffle again
//! (`Space`), and Open game page (`Enter` runs the primary action). Under
//! reduced motion it lands immediately.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, BoxShadow, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, point, px, rems,
};
use irori_core::{ExtraInfo, GameInfo, InstallPlatform, Runner};
use irori_extras::wiki::WikiInfo;
use irori_services::audio::sfx::{ShuffleSfx, stop_shuffle_sfx};
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtBackdrop, GameCover, StoreLogo, art_image, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible, reduce_motion};
use irori_ui::{Route, backend, models, navigate};

use super::dialog_width;
use crate::compat_badges::{CompatBadge, render_cover_pill};

mod synopsis;
#[cfg(test)]
use synopsis::MAX_SYNOPSIS_CHARS;
pub(crate) use synopsis::clean_synopsis;

const SHUFFLE_STEPS: usize = 15;
const INITIAL_DELAY_MS: f64 = 32.0;
const DELAY_GROWTH: f64 = 1.155;
const MAX_DELAY_MS: u64 = 240;
const MAX_TAG_PILLS: usize = 5;
const SHUFFLE_COVER_WIDTH_REM: f32 = 11.5;

/// Ten tag/genre-aware thematic kicker i18n keys (checked in specificity order
/// so niche genres like Souls-like, Horror, Co-op or Retro are not drowned out
/// by broad tags like Action or Indie).
pub(crate) const THEMATIC_KICKERS: [(&str, &[&str]); 10] = [
    (
        "library.shuffle.kicker.souls",
        &[
            "souls",
            "soulslike",
            "souls-like",
            "difficult",
            "roguelike",
            "roguelite",
            "metroidvania",
            "precision platformer",
            "hardcore",
            "bullet hell",
        ],
    ),
    (
        "library.shuffle.kicker.horror",
        &[
            "horror",
            "terror",
            "survival horror",
            "psychological horror",
            "zombies",
            "lovecraftian",
        ],
    ),
    (
        "library.shuffle.kicker.coop",
        &[
            "co-op",
            "coop",
            "cooperative",
            "cooperativo",
            "multiplayer",
            "multijogador",
            "local co-op",
            "online co-op",
            "split screen",
            "party",
        ],
    ),
    (
        "library.shuffle.kicker.retro",
        &[
            "retro",
            "pixel graphics",
            "classic",
            "clássico",
            "arcade",
            "8-bit",
            "16-bit",
            "old school",
            "boomer shooter",
        ],
    ),
    (
        "library.shuffle.kicker.scifi",
        &[
            "sci-fi",
            "scifi",
            "science fiction",
            "ficção científica",
            "cyberpunk",
            "space",
            "espacial",
            "futuristic",
            "mechs",
        ],
    ),
    (
        "library.shuffle.kicker.rpg",
        &[
            "rpg",
            "jrpg",
            "crpg",
            "arpg",
            "action rpg",
            "role-playing",
            "role playing",
            "fantasy",
            "fantasia",
        ],
    ),
    (
        "library.shuffle.kicker.strategy",
        &[
            "strategy",
            "estratégia",
            "puzzle",
            "quebra-cabeça",
            "quebra-cabeca",
            "tactics",
            "tactical",
            "turn-based",
            "4x",
            "city builder",
            "card game",
            "deckbuilder",
            "management",
        ],
    ),
    (
        "library.shuffle.kicker.indie_cozy",
        &[
            "cozy",
            "aconchegante",
            "relaxing",
            "relaxante",
            "wholesome",
            "casual",
            "farming",
            "life sim",
            "walking simulator",
            "indie",
        ],
    ),
    (
        "library.shuffle.kicker.action",
        &[
            "action",
            "ação",
            "acao",
            "shooter",
            "fps",
            "fighting",
            "hack and slash",
            "beat 'em up",
            "racing",
            "corrida",
            "tiro",
            "luta",
        ],
    ),
    (
        "library.shuffle.kicker.adventure",
        &[
            "adventure",
            "aventura",
            "story rich",
            "open world",
            "mundo aberto",
            "exploration",
            "exploração",
            "platformer",
            "visual novel",
            "narrative",
        ],
    ),
];

/// Ten warm hearth / bonfire / backlog lines used as fallback (and mixed in
/// occasionally so even richly tagged libraries still surface Irori's voice).
pub(crate) const HEARTH_KICKERS: [&str; 10] = [
    "library.shuffle.kicker.hearth_1",
    "library.shuffle.kicker.hearth_2",
    "library.shuffle.kicker.hearth_3",
    "library.shuffle.kicker.hearth_4",
    "library.shuffle.kicker.hearth_5",
    "library.shuffle.kicker.hearth_6",
    "library.shuffle.kicker.hearth_7",
    "library.shuffle.kicker.hearth_8",
    "library.shuffle.kicker.hearth_9",
    "library.shuffle.kicker.hearth_10",
];

/// Primary action offered once the shuffle reel lands on a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShufflePrimary {
    Play,
    Install,
}

/// Decide the primary action for a shuffle winner.
///
/// Offers [`ShufflePrimary::Play`] only when the game is truly installed and
/// available (or a web app); offers [`ShufflePrimary::Install`] when
/// uninstalled or its files went missing and the store can install it; returns
/// `None` when neither applies (e.g. third-party non-installable or a sideload
/// whose program went missing).
pub(crate) fn shuffle_primary_action(game: &GameInfo, missing: bool) -> Option<ShufflePrimary> {
    let sideload = game.runner() == Runner::Sideload;
    let browser =
        game.browser_url.is_some() || game.installed_platform() == Some(InstallPlatform::Browser);
    if game.is_installed && (!missing || browser) {
        Some(ShufflePrimary::Play)
    } else if game.installable && !sideload {
        Some(ShufflePrimary::Install)
    } else {
        None
    }
}

/// Decelerating step intervals (in milliseconds) for the shuffle reel.
pub(crate) fn shuffle_delays_ms(steps: usize) -> Vec<u64> {
    let mut delay = INITIAL_DELAY_MS;
    let mut out = Vec::with_capacity(steps);
    for _ in 0..steps {
        out.push((delay.round() as u64).min(MAX_DELAY_MS));
        delay *= DELAY_GROWTH;
    }
    out
}

/// Fast SplitMix64 step for unbiased reel shuffling.
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Build a randomized reel of `count` indices sampled uniformly across the
/// entire `pool` (excluding `winner` while other games exist so the winner is
/// never spoiled mid-spin). When the pool is large enough, every frame is
/// unique; for tiny pools, fresh permutations are chained with no back-to-back
/// duplicates.
pub(crate) fn build_reel(
    pool: &[Arc<GameInfo>],
    winner: &GameInfo,
    count: usize,
    seed: u64,
) -> Vec<usize> {
    if pool.is_empty() || count == 0 {
        return Vec::new();
    }
    let winner_id = winner.id();
    let mut eligible: Vec<usize> = pool
        .iter()
        .enumerate()
        .filter(|(_, g)| g.id() != winner_id)
        .map(|(ix, _)| ix)
        .collect();
    if eligible.is_empty() {
        return vec![0; count];
    }
    let mut rng = seed;
    let n = eligible.len();
    if n >= count {
        for i in 0..count {
            let j = i + (splitmix64(&mut rng) as usize % (n - i));
            eligible.swap(i, j);
        }
        eligible.truncate(count);
        return eligible;
    }
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        for i in 0..n {
            let j = i + (splitmix64(&mut rng) as usize % (n - i));
            eligible.swap(i, j);
        }
        if n > 1 && out.last() == eligible.first() {
            eligible.swap(0, 1);
        }
        let take = (count - out.len()).min(n);
        out.extend_from_slice(&eligible[..take]);
    }
    out
}

/// Return all thematic kicker keys matching `game`'s tags, genres, or emulated
/// system, in priority order.
pub(crate) fn matching_theme_keys(game: &GameInfo, extra: Option<&ExtraInfo>) -> Vec<&'static str> {
    let terms: Vec<String> = game
        .store_tags
        .iter()
        .map(Arc::as_ref)
        .chain(game.genres.iter().map(String::as_str))
        .chain(
            extra
                .into_iter()
                .flat_map(|e| e.genres.iter().map(String::as_str)),
        )
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let mut matched = Vec::new();
    for (key, needles) in THEMATIC_KICKERS {
        let hit = if key == "library.shuffle.kicker.retro" && game.system.is_some() {
            true
        } else {
            terms
                .iter()
                .any(|term| needles.iter().any(|needle| term_matches(term, needle)))
        };
        if hit {
            matched.push(key);
        }
    }
    matched
}

fn term_matches(term: &str, needle: &str) -> bool {
    if term == needle {
        return true;
    }
    // Avoid short substring false positives like "rpg" inside unrelated words
    // unless bounded by non-alphanumeric separators.
    if needle.len() <= 4 {
        term.split(|c: char| !c.is_alphanumeric())
            .any(|part| part == needle)
    } else {
        term.contains(needle)
    }
}

/// Pick one of the 20 localized kicker keys for `game` given a spin `seed`.
///
/// Prefers matching thematic tag/genre lines (mixing in a warm hearth line on
/// every 5th seed so richly tagged libraries still see the full set), and falls
/// back across all 10 hearth/bonfire/backlog lines when no theme matches.
pub(crate) fn pick_kicker_key(
    game: &GameInfo,
    extra: Option<&ExtraInfo>,
    seed: usize,
) -> &'static str {
    let themes = matching_theme_keys(game, extra);
    if themes.is_empty() {
        return HEARTH_KICKERS[seed % HEARTH_KICKERS.len()];
    }
    if seed % 5 == 4 {
        return HEARTH_KICKERS[(seed / 5) % HEARTH_KICKERS.len()];
    }
    themes[seed % themes.len()]
}

/// Extract a four-digit release year (`1970..=2100`) from store date strings
/// such as `"2022-02-25"`, `"Feb 25, 2022"`, `"25 Feb, 2022"`, or `"2022"`.
pub(crate) fn extract_year(date: &str) -> Option<String> {
    let bytes = date.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        let slice = &bytes[i..i + 4];
        if !slice.iter().all(u8::is_ascii_digit) {
            continue;
        }
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
        let next_ok = i + 4 == bytes.len() || !bytes[i + 4].is_ascii_digit();
        if !prev_ok || !next_ok {
            continue;
        }
        if let Ok(year_str) = std::str::from_utf8(slice)
            && let Ok(year) = year_str.parse::<u16>()
            && (1970..=2100).contains(&year)
        {
            return Some(year_str.to_owned());
        }
    }
    None
}

/// Up to [`MAX_TAG_PILLS`] deduplicated tag/genre display pills for a game
/// (preserving order: user store tags first, then genres).
pub(crate) fn collect_tag_pills(game: &GameInfo, extra: Option<&ExtraInfo>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(MAX_TAG_PILLS);
    for raw in game
        .store_tags
        .iter()
        .map(Arc::as_ref)
        .chain(game.genres.iter().map(String::as_str))
        .chain(
            extra
                .into_iter()
                .flat_map(|e| e.genres.iter().map(String::as_str)),
        )
    {
        let label = raw.trim();
        if label.is_empty() {
            continue;
        }
        if seen.insert(label.to_lowercase()) {
            out.push(label.to_owned());
            if out.len() >= MAX_TAG_PILLS {
                break;
            }
        }
    }
    out
}

/// First available raw description for `winner`, preferring concise store
/// summaries when loaded.
fn raw_synopsis<'a>(winner: &'a GameInfo, extra: Option<&'a ExtraInfo>) -> Option<&'a str> {
    extra
        .and_then(|e| e.short_description.as_deref())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            winner
                .description
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            winner
                .extra
                .as_ref()
                .and_then(|e| e.short_description.as_deref().or(e.description.as_deref()))
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            extra
                .and_then(|e| e.description.as_deref())
                .filter(|s| !s.trim().is_empty())
        })
}

fn wiki_critic_score(wiki: &WikiInfo) -> Option<u8> {
    let pcgw = wiki.pcgamingwiki.as_ref()?;
    [
        &pcgw.metacritic.score,
        &pcgw.opencritic.score,
        &pcgw.igdb.score,
    ]
    .into_iter()
    .find_map(|raw| {
        raw.trim()
            .parse::<u8>()
            .ok()
            .filter(|&n| (1..=100).contains(&n))
    })
}

fn wiki_hltb_hours(wiki: &WikiInfo) -> Option<u32> {
    let hltb = wiki.howlongtobeat.as_ref()?;
    if hltb.main_story > 0 {
        Some(hltb.main_story)
    } else if hltb.main_extra > 0 {
        Some(hltb.main_extra)
    } else {
        None
    }
}

fn wiki_hltb_tooltip(wiki: &WikiInfo) -> Option<SharedString> {
    let hltb = wiki.howlongtobeat.as_ref()?;
    let mut parts: Vec<String> = Vec::new();
    if hltb.main_story > 0 {
        parts.push(
            t_args(
                "library.shuffle.hltb_main",
                &[("hours", &hltb.main_story.to_string())],
            )
            .to_string(),
        );
    }
    if hltb.main_extra > 0 {
        parts.push(
            t_args(
                "library.shuffle.hltb_extra",
                &[("hours", &hltb.main_extra.to_string())],
            )
            .to_string(),
        );
    }
    if hltb.completionist > 0 {
        parts.push(
            t_args(
                "library.shuffle.hltb_complete",
                &[("hours", &hltb.completionist.to_string())],
            )
            .to_string(),
        );
    }
    (!parts.is_empty()).then(|| SharedString::from(parts.join(" · ")))
}

fn wiki_year(wiki: &WikiInfo) -> Option<String> {
    if let Some(y) = wiki
        .howlongtobeat
        .as_ref()
        .and_then(|h| h.release_year)
        .filter(|&y| (1970..=2100).contains(&y))
    {
        return Some(y.to_string());
    }
    wiki.pcgamingwiki
        .as_ref()?
        .release_dates
        .iter()
        .find_map(|entry| extract_year(entry))
}

struct ShuffleDialog {
    pool: Vec<Arc<GameInfo>>,
    winner: Arc<GameInfo>,
    shown: Arc<GameInfo>,
    landed: bool,
    landed_kicker: Option<&'static str>,
    spin_count: usize,
    extra: Option<ExtraInfo>,
    wiki: Option<Arc<WikiInfo>>,
    loading_extra: bool,
    compat: Option<CompatBadge>,
    muted: bool,
    images: Entity<LruImageCache>,
    focus: FocusHandle,
    _spin: Option<Task<()>>,
    _extra_task: Option<Task<()>>,
    _wiki_task: Option<Task<()>>,
    _compat_task: Option<Task<()>>,
}

impl Drop for ShuffleDialog {
    fn drop(&mut self) {
        stop_shuffle_sfx();
    }
}

impl ShuffleDialog {
    fn new(
        pool: Vec<Arc<GameInfo>>,
        winner: Arc<GameInfo>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let winner = models(cx).library.read(cx).snapshot.materialize(&winner);
        let images = LruImageCache::new(24, cx);
        let muted = !models(cx).settings.read(cx).app.ui.shuffle_sounds;
        let seed = (irori_core::util::unix_now() as usize)
            .wrapping_add(winner.title.len())
            .wrapping_add(pool.len());
        let mut this = Self {
            shown: winner.clone(),
            pool,
            winner,
            landed: false,
            landed_kicker: None,
            spin_count: seed,
            extra: None,
            wiki: None,
            loading_extra: false,
            compat: None,
            muted,
            images,
            focus: cx.focus_handle(),
            _spin: None,
            _extra_task: None,
            _wiki_task: None,
            _compat_task: None,
        };
        this.start_spin(window, cx);
        this
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.muted = !self.muted;
        if self.muted {
            stop_shuffle_sfx();
        }
        let enabled = !self.muted;
        let b = backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.settings.update_app(|s| s.ui.shuffle_sounds = enabled);
        })
        .detach();
        cx.notify();
    }

    fn start_spin(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Cancel any previous winner's background lookups immediately.
        self.extra = None;
        self.wiki = None;
        self.loading_extra = false;
        self.compat = None;
        self.landed_kicker = None;
        self._extra_task = None;
        self._wiki_task = None;
        self._compat_task = None;

        // Kick off winner metadata + wiki (HLTB/scores/compat) lookups while
        // the reel spins so the showcase card is populated as soon as it lands.
        self.load_winner_enrichment(cx);

        if reduce_motion(cx) || self.pool.len() <= 1 {
            self.shown = self.winner.clone();
            self.landed = true;
            self.landed_kicker = Some(pick_kicker_key(
                &self.winner,
                self.extra.as_ref(),
                self.spin_count,
            ));
            self._spin = None;
            if !self.muted {
                backend(cx).play_shuffle_sfx(ShuffleSfx::Land);
            }
            cx.notify();
            return;
        }
        self.landed = false;
        let delays = shuffle_delays_ms(SHUFFLE_STEPS);
        let seed = crate::random::roll().wrapping_add(self.spin_count as u64);
        let reel = build_reel(&self.pool, &self.winner, delays.len(), seed);
        if let Some(first) = reel.first().and_then(|&ix| self.pool.get(ix)) {
            self.shown = first.clone();
        }
        // Pre-warm only this spin's sampled covers and the winner in ArtStore
        // so rapid reel frames render crisp covers without blank flashes.
        let cover_px = physical_width(rems(SHUFFLE_COVER_WIDTH_REM), window);
        for url in reel
            .iter()
            .filter_map(|&ix| self.pool.get(ix).and_then(|g| g.cover_art()))
            .chain(self.winner.cover_art())
        {
            let _ = art_image(url, cover_px, false, cx);
        }
        let total_steps = delays.len().max(1) as f32;
        self._spin = Some(cx.spawn(async move |this, cx| {
            let mut reel_iter = reel.into_iter().skip(1);
            for (step, ms) in delays.into_iter().enumerate() {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let Some(ix) = reel_iter.next() else {
                    break;
                };
                let keep_going = this
                    .update(cx, |this, cx| {
                        if let Some(game) = this.pool.get(ix) {
                            this.shown = game.clone();
                            if !this.muted {
                                let progress = (step + 1) as f32 / total_steps;
                                backend(cx)
                                    .play_shuffle_sfx(ShuffleSfx::tick_for_progress(progress));
                            }
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !keep_going {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.shown = this.winner.clone();
                this.landed = true;
                this.landed_kicker = Some(pick_kicker_key(
                    &this.winner,
                    this.extra.as_ref(),
                    this.spin_count,
                ));
                this._spin = None;
                if !this.muted {
                    backend(cx).play_shuffle_sfx(ShuffleSfx::Land);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Load cached compatibility (disk-only, zero network) and fetch missing
    /// store synopsis/score via `Backend::extra_info` plus HLTB/scores/compat
    /// via `Backend::wiki_info` in parallel while the reel spins. All tasks
    /// cancel automatically when dropped on close or reshuffle.
    fn load_winner_enrichment(&mut self, cx: &mut Context<Self>) {
        let winner = self.winner.clone();
        let target_id = winner.id();
        let b = backend(cx);

        // Disk-cached ProtonDB / Steam Deck badge (always safe, zero network).
        let compat_backend = b.clone();
        let compat_game = winner.clone();
        let compat_id = target_id.clone();
        let compat_job = irori_ui::run(cx, async move {
            Ok(compat_backend
                .cached_compat(&compat_game)
                .await
                .flatten()
                .and_then(|c| CompatBadge::from_compat(&c)))
        });
        self._compat_task = Some(cx.spawn(async move |this, cx| {
            let badge = compat_job.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if this.winner.id() == compat_id {
                    if badge.is_some() {
                        this.compat = badge;
                    }
                    this._compat_task = None;
                    cx.notify();
                }
            });
        }));

        if b.working_offline() {
            return;
        }

        // Parallel PCGamingWiki / HLTB / live ProtonDB+Deck lookup so
        // uninstalled games land with rich metadata instead of bare titles.
        let wiki_backend = b.clone();
        let wiki_game = winner.clone();
        let wiki_id = target_id.clone();
        let wiki_job = irori_ui::run(cx, async move { wiki_backend.wiki_info(&wiki_game).await });
        self._wiki_task = Some(cx.spawn(async move |this, cx| {
            let result = wiki_job.await;
            let _ = this.update(cx, |this, cx| {
                if this.winner.id() == wiki_id {
                    this._wiki_task = None;
                    if let Ok(info) = result {
                        if this.compat.is_none() {
                            this.compat = info.steam.as_ref().and_then(CompatBadge::from_compat);
                        }
                        this.wiki = Some(info);
                    }
                    cx.notify();
                }
            });
        }));

        // Fetch `extra_info` when synopsis, score, year, developer, or tags are missing.
        let has_synopsis = raw_synopsis(&winner, None)
            .and_then(clean_synopsis)
            .is_some();
        let needs_extra = !has_synopsis
            || winner.rating.is_none()
            || winner.release_date.is_none()
            || winner.developer.is_none()
            || (winner.store_tags.is_empty() && winner.genres.is_empty());
        if !needs_extra {
            return;
        }

        self.loading_extra = !has_synopsis;
        let extra_backend = b;
        let extra_id = target_id;
        let fetch_id = extra_id.clone();
        let extra_job = irori_ui::run(cx, async move { extra_backend.extra_info(&fetch_id).await });
        self._extra_task = Some(cx.spawn(async move |this, cx| {
            let result = extra_job.await;
            let _ = this.update(cx, |this, cx| {
                if this.winner.id() == extra_id {
                    this.loading_extra = false;
                    this._extra_task = None;
                    if let Ok(info) = result {
                        this.extra = Some(info);
                    }
                    cx.notify();
                }
            });
        }));
    }

    fn reshuffle(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((pool, winner)) = crate::random::pick_for_shuffle(cx) else {
            return;
        };
        self.pool = pool;
        self.winner = models(cx).library.read(cx).snapshot.materialize(&winner);
        self.spin_count = self.spin_count.wrapping_add(1);
        self.start_spin(window, cx);
    }

    fn trigger_primary(&self, window: &mut Window, cx: &mut Context<Self>) {
        let winner_id = self.winner.id();
        let missing =
            self.winner.is_installed && crate::view::remove::is_game_unavailable(&winner_id, cx);
        let action = shuffle_primary_action(&self.winner, missing);
        window.close_dialog(cx);
        match action {
            Some(ShufflePrimary::Play) => {
                window.defer(cx, move |window, cx| {
                    irori_ui::hooks::play_game(winner_id, window, cx);
                });
            }
            Some(ShufflePrimary::Install) => {
                window.defer(cx, move |window, cx| {
                    irori_ui::hooks::install_game(winner_id, window, cx);
                });
            }
            None => navigate(Route::Game(winner_id), cx),
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        if m.control || m.platform || m.alt {
            return;
        }
        // Only handle modal-level Space/Enter shortcuts while the modal itself
        // holds focus; if the user tabbed onto a button (Open game page, Close,
        // Shuffle again), let that button handle Enter/Space without hijacking
        // or double-triggering it.
        if !self.focus.is_focused(window) {
            return;
        }
        match event.keystroke.key.as_str() {
            "space" => {
                cx.stop_propagation();
                self.reshuffle(window, cx);
            }
            "enter" if self.landed => {
                cx.stop_propagation();
                self.trigger_primary(window, cx);
            }
            _ => {}
        }
    }
}

fn stat_pill(
    icon: IconName,
    icon_color: gpui_kit::Hsla,
    label: SharedString,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(theme.secondary.opacity(0.72))
        .border_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .items_center()
        .font_family(theme.mono_font_family.clone())
        .text_xs()
        .font_semibold()
        .text_color(theme.foreground)
        .child(Icon::new(icon).xsmall().text_color(icon_color))
        .child(label)
        .into_any_element()
}

impl Render for ShuffleDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let secondary = theme.secondary;
        let radius = theme.radius_lg;
        let active_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
        let landed = self.landed;
        let winner = self.winner.clone();
        let winner_id = winner.id();
        let missing =
            winner.is_installed && crate::view::remove::is_game_unavailable(&winner_id, cx);
        let primary_action = shuffle_primary_action(&winner, missing);
        let minutes = models(cx).library.read(cx).playtime_minutes(&winner_id);

        let extra = self.extra.as_ref();
        let wiki = self.wiki.as_deref();
        let hero_art = if landed {
            winner.hero_art().map(str::to_owned)
        } else {
            self.shown.hero_art().map(str::to_owned)
        };

        let glow = landed.then(|| BoxShadow {
            color: primary.opacity(0.45),
            offset: point(px(0.), px(12.)),
            blur_radius: px(32.),
            spread_radius: px(-6.),
            inset: false,
        });

        let kicker_text = if landed {
            let key = self
                .landed_kicker
                .unwrap_or_else(|| pick_kicker_key(&winner, extra, self.spin_count));
            t(key)
        } else {
            t("library.shuffle.shuffling")
        };

        let year = winner
            .release_date
            .as_deref()
            .and_then(extract_year)
            .or_else(|| {
                extra
                    .and_then(|e| e.release_date.as_deref())
                    .and_then(extract_year)
            })
            .or_else(|| wiki.and_then(wiki_year));
        let developer = winner
            .developer
            .as_deref()
            .filter(|d| !d.trim().is_empty())
            .or_else(|| {
                extra
                    .and_then(|e| e.developers.first())
                    .map(String::as_str)
                    .filter(|d| !d.trim().is_empty())
            });
        let mut meta_parts: Vec<String> = vec![winner.runner().store_name().to_owned()];
        if let Some(y) = year {
            meta_parts.push(y);
        }
        if let Some(dev) = developer {
            meta_parts.push(dev.trim().to_owned());
        }
        if missing {
            meta_parts.push(t("library.caption.files_missing").to_string());
        }
        let meta_line = meta_parts.join(" · ");

        let score = winner
            .rating
            .or_else(|| extra.and_then(|e| e.score.as_ref()).map(|s| s.score))
            .or_else(|| wiki.and_then(wiki_critic_score));
        let score_color = score.map(|s| {
            if s >= 75 {
                theme.success
            } else if s >= 50 {
                theme.warning
            } else {
                muted
            }
        });
        let hltb_hours = wiki.and_then(wiki_hltb_hours);
        let hltb_tip = wiki.and_then(wiki_hltb_tooltip);
        let loading_hltb = hltb_hours.is_none() && self._wiki_task.is_some();
        let playtime_text = crate::format::playtime(minutes);
        let compat_pill = self
            .compat
            .filter(|b| b.tier.is_some())
            .map(|badge| render_cover_pill(badge, secondary.opacity(0.85), cx));
        let has_stats = score.is_some()
            || hltb_hours.is_some()
            || loading_hltb
            || playtime_text.is_some()
            || compat_pill.is_some();
        let hltb_color = legible(theme.info, &[theme.background], ICON_CONTRAST, cx);
        let playtime_color = legible(theme.chart_5, &[theme.background], ICON_CONTRAST, cx);
        let store_logo = StoreLogo::of_runner(winner.runner());

        let mut tag_pills = collect_tag_pills(&winner, extra);
        if tag_pills.len() < MAX_TAG_PILLS
            && let Some(pcgw) = wiki.and_then(|w| w.pcgamingwiki.as_ref())
        {
            let mut seen: HashSet<String> = tag_pills.iter().map(|s| s.to_lowercase()).collect();
            for genre in &pcgw.genres {
                let label = genre.trim();
                if !label.is_empty() && seen.insert(label.to_lowercase()) {
                    tag_pills.push(label.to_owned());
                    if tag_pills.len() >= MAX_TAG_PILLS {
                        break;
                    }
                }
            }
        }
        let synopsis = raw_synopsis(&winner, extra).and_then(clean_synopsis);
        let has_synopsis = synopsis.is_some();

        let is_dark = theme.mode.is_dark();
        let top_sheen = if is_dark {
            gpui_kit::white().opacity(0.10)
        } else {
            gpui_kit::white().opacity(0.50)
        };
        let cover_edge = if is_dark {
            gpui_kit::white().opacity(0.12)
        } else {
            gpui_kit::black().opacity(0.08)
        };
        let fav = models(cx).library.read(cx).is_favourite(&winner_id);
        let fav_color = legible(theme.warning, &[theme.secondary], TEXT_CONTRAST, cx);
        let fav_id = winner_id.clone();
        let cover_open_id = winner_id.clone();
        let action_id = winner_id.clone();
        let open_id = winner_id;

        let right_column: AnyElement = if landed {
            v_flex()
                .flex_1()
                .min_w_0()
                .pr_12()
                .gap_2p5()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .font_semibold()
                        .text_color(active_fg)
                        .child(Icon::new(IconName::Sparkles).xsmall().flex_shrink_0())
                        .child(div().min_w_0().truncate().child(kicker_text)),
                )
                .child(
                    div()
                        .debug_selector(|| "shuffle-winner-title".into())
                        .text_xl()
                        .font_extrabold()
                        .text_color(fg)
                        .text_ellipsis()
                        .line_clamp(2)
                        .child(winner.title.clone()),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(muted)
                        .when_some(store_logo, |row, logo| {
                            row.child(logo.icon().size(px(13.)).text_color(fg.opacity(0.82)))
                        })
                        .child(div().min_w_0().truncate().child(meta_line)),
                )
                .when(has_stats, |el| {
                    el.child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .when_some(score.zip(score_color), |row, (s, color)| {
                                row.child(stat_pill(
                                    IconName::Star,
                                    color,
                                    t_args("library.shuffle.score", &[("score", &s.to_string())]),
                                    cx,
                                ))
                            })
                            .when_some(hltb_hours, |row, hours| {
                                let label = t_args(
                                    "library.shuffle.hltb",
                                    &[("hours", &hours.to_string())],
                                );
                                let tip = hltb_tip.clone();
                                row.child(
                                    h_flex()
                                        .id("shuffle-hltb-pill")
                                        .debug_selector(|| "shuffle-hltb-pill".into())
                                        .gap_1()
                                        .px_2p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(theme.info.opacity(0.14))
                                        .border_1()
                                        .border_color(theme.info.opacity(0.45))
                                        .items_center()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(fg)
                                        .child(
                                            Icon::new(IconName::Timer)
                                                .xsmall()
                                                .text_color(hltb_color),
                                        )
                                        .child(label)
                                        .when_some(tip, |el, text| {
                                            el.tooltip(move |window, cx| {
                                                Tooltip::new(text.clone()).build(window, cx)
                                            })
                                        }),
                                )
                            })
                            .when(loading_hltb, |row| {
                                row.child(Skeleton::new().h_5().w(rems(4.8)).rounded_full())
                            })
                            .when_some(playtime_text, |row, pt| {
                                row.child(stat_pill(IconName::Clock, playtime_color, pt.into(), cx))
                            })
                            .children(compat_pill),
                    )
                })
                .when(!tag_pills.is_empty(), |el| {
                    el.child(
                        h_flex()
                            .flex_wrap()
                            .gap_1p5()
                            .children(tag_pills.into_iter().map(|tag| {
                                div()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(secondary.opacity(0.58))
                                    .border_1()
                                    .border_color(irori_ui::surface::hairline_color(cx))
                                    .text_xs()
                                    .text_color(muted)
                                    .child(tag)
                            })),
                    )
                })
                .when_some(synopsis, |el, text| {
                    el.child(
                        div()
                            .debug_selector(|| "shuffle-synopsis".into())
                            .pt_0p5()
                            .text_sm()
                            .text_color(fg.opacity(0.88))
                            .text_ellipsis()
                            .line_clamp(3)
                            .child(text),
                    )
                })
                .when(!has_synopsis && self.loading_extra, |el| {
                    el.child(
                        v_flex()
                            .pt_1()
                            .gap_1p5()
                            .child(Skeleton::new().h_3().w_full())
                            .child(Skeleton::new().h_3().w(rems(14.))),
                    )
                })
                .into_any_element()
        } else {
            v_flex()
                .flex_1()
                .min_w_0()
                .pr_12()
                .gap_2p5()
                .pt_2()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .font_semibold()
                        .text_color(active_fg)
                        .child(Icon::new(IconName::Dices).xsmall().flex_shrink_0())
                        .child(kicker_text),
                )
                .child(
                    div()
                        .text_xl()
                        .font_extrabold()
                        .text_color(muted)
                        .text_ellipsis()
                        .line_clamp(2)
                        .child(self.shown.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted.opacity(0.75))
                        .truncate()
                        .child(self.shown.runner().store_name()),
                )
                .into_any_element()
        };

        let footer = h_flex()
            .w_full()
            .min_h(rems(2.5))
            .pt_3()
            .border_t_1()
            .border_color(irori_ui::surface::hairline_color(cx))
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("shuffle-again")
                    .debug_selector(|| "shuffle-again".into())
                    .outline()
                    .rounded_full()
                    .icon(IconName::Dices)
                    .label(t("library.shuffle.again"))
                    .tooltip(t("library.shuffle.again_hint"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus.focus(window, cx);
                        this.reshuffle(window, cx);
                    })),
            )
            .child(h_flex().items_center().gap_2().when(landed, |el| {
                let fav_btn = {
                    let btn = Button::new("shuffle-favourite")
                        .rounded_full()
                        .icon(if fav {
                            Icon::new(IconName::StarFill).text_color(fav_color)
                        } else {
                            Icon::new(IconName::Star)
                        })
                        .tooltip(if fav {
                            t("library.command.remove_favourite")
                        } else {
                            t("library.command.add_favourite")
                        })
                        .on_click(move |_, _, cx| {
                            let b = backend(cx);
                            let id = fav_id.clone();
                            let next = !fav;
                            irori_ui::state::run_infallible(cx, async move {
                                b.userdata.set_favourite(&id, next);
                            })
                            .detach();
                        });
                    if fav {
                        btn.outline()
                            .bg(theme.warning.opacity(0.16))
                            .border_color(theme.warning.opacity(0.55))
                    } else {
                        btn.outline()
                    }
                };
                let open_btn = Button::new("shuffle-open")
                    .debug_selector(|| "shuffle-open".into())
                    .rounded_full()
                    .icon(IconName::ExternalLink)
                    .label(t("library.command.open_page"))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        navigate(Route::Game(open_id.clone()), cx);
                    });
                let open_btn = if primary_action.is_some() {
                    open_btn.ghost()
                } else {
                    open_btn.primary()
                };
                el.child(fav_btn)
                    .child(open_btn)
                    .when_some(primary_action, |el, action| {
                        let (primary_icon, primary_label) = match action {
                            ShufflePrimary::Play => (IconName::Play, t("library.command.play")),
                            ShufflePrimary::Install => {
                                (IconName::Download, t("library.command.install"))
                            }
                        };
                        el.child(
                            div()
                                .rounded_full()
                                .shadow(vec![BoxShadow {
                                    color: primary.opacity(0.35),
                                    offset: point(px(0.), px(4.)),
                                    blur_radius: px(16.),
                                    spread_radius: px(-2.),
                                    inset: false,
                                }])
                                .child(
                                    Button::new("shuffle-primary")
                                        .debug_selector(|| "shuffle-primary".into())
                                        .primary()
                                        .rounded_full()
                                        .icon(primary_icon)
                                        .label(primary_label)
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let id = action_id.clone();
                                            window.defer(cx, move |window, cx| match action {
                                                ShufflePrimary::Play => {
                                                    irori_ui::hooks::play_game(id, window, cx);
                                                }
                                                ShufflePrimary::Install => {
                                                    irori_ui::hooks::install_game(id, window, cx);
                                                }
                                            });
                                        }),
                                ),
                        )
                    })
            }));

        div()
            .image_cache(self.images.clone())
            .id("library-shuffle-dialog")
            .debug_selector(|| "library-shuffle-dialog".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .w_full()
            .overflow_hidden()
            .rounded(radius)
            .child(
                ArtBackdrop::new(hero_art)
                    .radius(radius)
                    .strength(0.75)
                    .image_cache(&self.images),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(radius)
                    .right(radius)
                    .h(px(1.))
                    .bg(top_sheen),
            )
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .p_6()
                    .gap_5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap_6()
                            .child(
                                div()
                                    .id("shuffle-cover-open")
                                    .relative()
                                    .flex_none()
                                    .rounded(radius)
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(cover_edge)
                                    .when_some(glow, |el, shadow| el.shadow(vec![shadow]))
                                    .when(landed, |el| {
                                        el.cursor_pointer()
                                            .hover(move |s| s.border_color(primary.opacity(0.85)))
                                            .on_click(move |_, window, cx| {
                                                window.close_dialog(cx);
                                                navigate(Route::Game(cover_open_id.clone()), cx);
                                            })
                                    })
                                    .child(
                                        GameCover::new(self.shown.clone())
                                            .width(rems(SHUFFLE_COVER_WIDTH_REM))
                                            .radius(radius),
                                    ),
                            )
                            .child(right_column),
                    )
                    .child(footer),
            )
            .child(
                h_flex()
                    .absolute()
                    .top_3()
                    .right_3()
                    .items_center()
                    .gap_0p5()
                    .p_0p5()
                    .rounded_full()
                    .bg(secondary.opacity(0.72))
                    .border_1()
                    .border_color(irori_ui::surface::hairline_strong(cx))
                    .child(
                        Button::new("shuffle-mute")
                            .debug_selector(|| "shuffle-mute".into())
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(if self.muted {
                                IconName::VolumeX
                            } else {
                                IconName::Volume2
                            })
                            .tooltip(if self.muted {
                                t("library.shuffle.unmute")
                            } else {
                                t("library.shuffle.mute")
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_mute(cx))),
                    )
                    .child(
                        Button::new("shuffle-close")
                            .debug_selector(|| "shuffle-close".into())
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::X)
                            .tooltip(t("library.shuffle.close"))
                            .on_click(|_, window, cx| {
                                stop_shuffle_sfx();
                                window.close_dialog(cx);
                            }),
                    ),
            )
    }
}

/// Open the "Surprise me" shuffle showcase modal for the current library
/// selection, or push a notice when no games are eligible.
pub fn open_shuffle_dialog(window: &mut Window, cx: &mut App) {
    let Some((pool, winner)) = crate::random::pick_for_shuffle(cx) else {
        window.push_notification(
            Notification::info(t("library.random.empty")).title(t("library.random.title")),
            cx,
        );
        return;
    };
    let view = cx.new(|cx| ShuffleDialog::new(pool, winner, window, cx));
    let width = dialog_width(window, 38.);
    let focus = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus.replace(false) {
            let handle = view.read(cx).focus.clone();
            handle.focus(window, cx);
        }
        let view = view.clone();
        dialog
            .close_button(false)
            .p_0()
            .w(width)
            .content(move |content, _, _| content.child(view.clone()))
    });
}

#[cfg(test)]
mod tests;
