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
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, BoxShadow, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, point, px, rems,
};
use irori_core::{ExtraInfo, GameInfo, InstallPlatform, Runner};
use irori_extras::wiki::WikiInfo;
use irori_services::audio::sfx::{ShuffleSfx, stop_shuffle_sfx, warm_shuffle_sfx};
use irori_ui::art::LruImageCache;
use irori_ui::components::Placeholder;
use irori_ui::components::{
    ArtBackdrop, CapsuleBtnVariant, GameCover, Pill, PillTone, StoreLogo, art_image,
    clamped_modal_width, physical_width, pill_div,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible, reduce_motion};
use irori_ui::surface::hairline_strong;
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use super::{CapsuleBtnExt as _, icon_btn, outline_btn, primary_btn};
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

/// Ten tag/genre-aware thematic kicker i18n keys in specificity order (`|`-separated needles).
pub(crate) const THEMATIC_KICKERS: [(&str, &str); 10] = [
    (
        "library.shuffle.kicker.souls",
        "souls|soulslike|souls-like|difficult|roguelike|roguelite|metroidvania|precision platformer|hardcore|bullet hell",
    ),
    (
        "library.shuffle.kicker.horror",
        "horror|terror|survival horror|psychological horror|zombies|lovecraftian",
    ),
    (
        "library.shuffle.kicker.coop",
        "co-op|coop|cooperative|cooperativo|multiplayer|multijogador|local co-op|online co-op|split screen|party",
    ),
    (
        "library.shuffle.kicker.retro",
        "retro|pixel graphics|classic|clássico|arcade|8-bit|16-bit|old school|boomer shooter",
    ),
    (
        "library.shuffle.kicker.scifi",
        "sci-fi|scifi|science fiction|ficção científica|cyberpunk|space|espacial|futuristic|mechs",
    ),
    (
        "library.shuffle.kicker.rpg",
        "rpg|jrpg|crpg|arpg|action rpg|role-playing|role playing|fantasy|fantasia",
    ),
    (
        "library.shuffle.kicker.strategy",
        "strategy|estratégia|puzzle|quebra-cabeça|quebra-cabeca|tactics|tactical|turn-based|4x|city builder|card game|deckbuilder|management",
    ),
    (
        "library.shuffle.kicker.indie_cozy",
        "cozy|aconchegante|relaxing|relaxante|wholesome|casual|farming|life sim|walking simulator|indie",
    ),
    (
        "library.shuffle.kicker.action",
        "action|ação|acao|shooter|fps|fighting|hack and slash|beat 'em up|racing|corrida|tiro|luta",
    ),
    (
        "library.shuffle.kicker.adventure",
        "adventure|aventura|story rich|open world|mundo aberto|exploration|exploração|platformer|visual novel|narrative",
    ),
];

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShufflePrimary {
    Play,
    Install,
}

pub(crate) fn shuffle_primary_action(game: &GameInfo, missing: bool) -> Option<ShufflePrimary> {
    let no_download = game.runner() == Runner::Sideload
        && !irori_ui_dialogs::library_model::romm::is_romm_pc_game(&game.id());
    let browser =
        game.browser_url.is_some() || game.installed_platform() == Some(InstallPlatform::Browser);
    if game.is_installed && (!missing || browser) {
        Some(ShufflePrimary::Play)
    } else if game.installable && !no_download {
        Some(ShufflePrimary::Install)
    } else {
        None
    }
}

pub(crate) fn shuffle_delays_ms(steps: usize) -> Vec<u64> {
    let mut delay = INITIAL_DELAY_MS;
    (0..steps)
        .map(|_| {
            let ms = (delay.round() as u64).min(MAX_DELAY_MS);
            delay *= DELAY_GROWTH;
            ms
        })
        .collect()
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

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
    let (mut rng, n) = (seed, eligible.len());
    let shuffle = |buf: &mut [usize], limit: usize, rng: &mut u64| {
        for i in 0..limit {
            let j = i + (splitmix64(rng) as usize % (buf.len() - i));
            buf.swap(i, j);
        }
    };
    if n >= count {
        shuffle(&mut eligible, count, &mut rng);
        eligible.truncate(count);
        return eligible;
    }
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        shuffle(&mut eligible, n, &mut rng);
        if n > 1 && out.last() == eligible.first() {
            eligible.swap(0, 1);
        }
        let take = (count - out.len()).min(n);
        out.extend_from_slice(&eligible[..take]);
    }
    out
}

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
    THEMATIC_KICKERS
        .into_iter()
        .filter(|(key, needles)| {
            (*key == "library.shuffle.kicker.retro" && game.system.is_some())
                || terms
                    .iter()
                    .any(|term| needles.split('|').any(|n| term_matches(term, n)))
        })
        .map(|(key, _)| key)
        .collect()
}

fn term_matches(term: &str, needle: &str) -> bool {
    if term == needle {
        true
    } else if needle.len() <= 4 {
        term.split(|c: char| !c.is_alphanumeric())
            .any(|part| part == needle)
    } else {
        term.contains(needle)
    }
}

pub(crate) fn pick_kicker_key(
    game: &GameInfo,
    extra: Option<&ExtraInfo>,
    seed: usize,
) -> &'static str {
    let themes = matching_theme_keys(game, extra);
    if themes.is_empty() {
        HEARTH_KICKERS[seed % HEARTH_KICKERS.len()]
    } else if seed % 5 == 4 {
        HEARTH_KICKERS[(seed / 5) % HEARTH_KICKERS.len()]
    } else {
        themes[seed % themes.len()]
    }
}

pub(crate) fn extract_year(date: &str) -> Option<String> {
    let bytes = date.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        let slice = bytes.get(i..i + 4)?;
        if !slice.iter().all(u8::is_ascii_digit)
            || (i > 0 && bytes[i - 1].is_ascii_digit())
            || (i + 4 < bytes.len() && bytes[i + 4].is_ascii_digit())
        {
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
        if !label.is_empty() && seen.insert(label.to_lowercase()) {
            out.push(label.to_owned());
            if out.len() >= MAX_TAG_PILLS {
                break;
            }
        }
    }
    out
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.trim().is_empty())
}

fn raw_synopsis<'a>(winner: &'a GameInfo, extra: Option<&'a ExtraInfo>) -> Option<&'a str> {
    non_empty(extra.and_then(|e| e.short_description.as_deref()))
        .or_else(|| non_empty(winner.description.as_deref()))
        .or_else(|| {
            non_empty(
                winner
                    .extra
                    .as_ref()
                    .and_then(|e| e.short_description.as_deref().or(e.description.as_deref())),
            )
        })
        .or_else(|| non_empty(extra.and_then(|e| e.description.as_deref())))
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
    let h = wiki.howlongtobeat.as_ref()?;
    [h.main_story, h.main_extra].into_iter().find(|&n| n > 0)
}

fn wiki_hltb_tooltip(wiki: &WikiInfo) -> Option<SharedString> {
    let h = wiki.howlongtobeat.as_ref()?;
    let mut parts = Vec::new();
    if h.main_story > 0 {
        parts.push(
            t_args(
                "library.shuffle.hltb_main",
                &[("hours", &h.main_story.to_string())],
            )
            .to_string(),
        );
    }
    if h.main_extra > 0 {
        parts.push(
            t_args(
                "library.shuffle.hltb_extra",
                &[("hours", &h.main_extra.to_string())],
            )
            .to_string(),
        );
    }
    if h.completionist > 0 {
        parts.push(
            t_args(
                "library.shuffle.hltb_complete",
                &[("hours", &h.completionist.to_string())],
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
        .find_map(|e| extract_year(e))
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
            muted: !models(cx).settings.read(cx).app.ui.shuffle_sounds,
            images: LruImageCache::new(24, cx),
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
        let (enabled, b) = (!self.muted, backend(cx));
        irori_ui::state::run_infallible(cx, async move {
            b.settings.update_app(|s| s.ui.shuffle_sounds = enabled);
        })
        .detach();
        cx.notify();
    }

    fn finish_landing(&mut self, cx: &mut Context<Self>) {
        self.shown = self.winner.clone();
        self.landed = true;
        self.landed_kicker = Some(pick_kicker_key(
            &self.winner,
            self.extra.as_ref(),
            self.spin_count,
        ));
        self._spin = None;
        if !self.muted {
            backend(cx).hw.play_shuffle_sfx(ShuffleSfx::Land);
        }
        cx.notify();
    }

    fn start_spin(&mut self, window: &Window, cx: &mut Context<Self>) {
        (
            self.extra,
            self.wiki,
            self.loading_extra,
            self.compat,
            self.landed_kicker,
        ) = (None, None, false, None, None);
        (self._extra_task, self._wiki_task, self._compat_task) = (None, None, None);
        self.load_winner_enrichment(cx);
        warm_shuffle_sfx(self.muted);

        if reduce_motion(cx) || self.pool.len() <= 1 {
            self.finish_landing(cx);
            return;
        }
        self.landed = false;
        let delays = shuffle_delays_ms(SHUFFLE_STEPS);
        let seed = crate::random::roll().wrapping_add(self.spin_count as u64);
        let reel = build_reel(&self.pool, &self.winner, delays.len(), seed);
        if let Some(first) = reel.first().and_then(|&ix| self.pool.get(ix)) {
            self.shown = first.clone();
        }
        let cover_px = physical_width(rems(SHUFFLE_COVER_WIDTH_REM), window);
        for url in reel
            .iter()
            .filter_map(|&ix| self.pool.get(ix).and_then(|g| g.cover_art()))
            .chain(self.winner.cover_art())
        {
            let _ = art_image(url, cover_px, false, cx);
        }
        self._spin = Some(cx.spawn(async move |this, cx| {
            let mut reel_iter = reel.into_iter().skip(1);
            for (step, ms) in delays.into_iter().enumerate() {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let Some(ix) = reel_iter.next() else { break };
                let ok = this
                    .update(cx, |this, cx| {
                        if let Some(game) = this.pool.get(ix) {
                            this.shown = game.clone();
                            if !this.muted {
                                let p = (step + 1) as f32 / SHUFFLE_STEPS as f32;
                                let sfx = ShuffleSfx::tick_for_progress(p);
                                backend(cx).hw.play_shuffle_sfx(sfx);
                            }
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !ok {
                    return;
                }
            }
            let _ = this.update(cx, Self::finish_landing);
        }));
        cx.notify();
    }

    fn spawn_winner_job<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        fut: impl std::future::Future<Output = anyhow::Result<T>> + Send + 'static,
        apply: impl FnOnce(&mut Self, anyhow::Result<T>) + 'static,
    ) -> Task<()> {
        let (target_id, job) = (self.winner.id(), irori_ui::run(cx, fut));
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.winner.id() == target_id {
                    apply(this, result);
                    cx.notify();
                }
            });
        })
    }

    fn load_winner_enrichment(&mut self, cx: &mut Context<Self>) {
        let (winner, b) = (self.winner.clone(), backend(cx));
        let (cm, cg) = (b.metadata.clone(), winner.clone());
        self._compat_task = Some(self.spawn_winner_job(
            cx,
            async move {
                let compat = cm.cached_compat(&cg).await.flatten();
                Ok(compat.as_ref().and_then(CompatBadge::from_compat))
            },
            |this, res| {
                if let Ok(Some(badge)) = res {
                    this.compat = Some(badge);
                }
                this._compat_task = None;
            },
        ));
        if b.working_offline() {
            return;
        }
        let (wb, wg) = (b.clone(), winner.clone());
        self._wiki_task = Some(self.spawn_winner_job(
            cx,
            async move { wb.metadata.wiki_info(&wg).await },
            |this, res| {
                this._wiki_task = None;
                if let Ok(info) = res {
                    if this.compat.is_none() {
                        this.compat = info.steam.as_ref().and_then(CompatBadge::from_compat);
                    }
                    this.wiki = Some(info);
                }
            },
        ));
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
        let fetch_id = winner.id();
        self._extra_task = Some(self.spawn_winner_job(
            cx,
            async move { b.metadata.extra_info(&fetch_id).await },
            |this, res| {
                this.loading_extra = false;
                this._extra_task = None;
                if let Ok(info) = res {
                    this.extra = Some(info);
                }
            },
        ));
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
            Some(ShufflePrimary::Play) => window.defer(cx, move |w, cx| {
                irori_ui::hooks::play_game(winner_id, w, cx)
            }),
            Some(ShufflePrimary::Install) => window.defer(cx, move |w, cx| {
                irori_ui::hooks::install_game(winner_id, w, cx)
            }),
            None => navigate(Route::Game(winner_id), cx),
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        if m.control || m.platform || m.alt || !self.focus.is_focused(window) {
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

    fn render_landed_info(
        &self,
        winner: &GameInfo,
        missing: bool,
        minutes: u64,
        kicker_text: SharedString,
        active_fg: gpui_kit::Hsla,
        cx: &App,
    ) -> AnyElement {
        let (c, theme, extra, wiki) = (
            UiColors::of(cx),
            cx.theme(),
            self.extra.as_ref(),
            self.wiki.as_deref(),
        );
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
        let developer = non_empty(winner.developer.as_deref())
            .or_else(|| non_empty(extra.and_then(|e| e.developers.first()).map(String::as_str)));
        let mut meta_parts = vec![winner.runner().store_name().to_owned()];
        meta_parts.extend(year);
        meta_parts.extend(developer.map(|d| d.trim().to_owned()));
        if missing {
            meta_parts.push(t("library.caption.files_missing").to_string());
        }
        let score = winner
            .rating
            .or_else(|| extra.and_then(|e| e.score.as_ref()).map(|s| s.score))
            .or_else(|| wiki.and_then(wiki_critic_score));
        let hltb_hours = wiki.and_then(wiki_hltb_hours);
        let hltb_tip = wiki.and_then(wiki_hltb_tooltip);
        let loading_hltb = hltb_hours.is_none() && self._wiki_task.is_some();
        let playtime_text = crate::format::playtime(minutes);
        let compat_pill = self
            .compat
            .and_then(|badge| render_cover_pill(badge, c.secondary.opacity(0.85), cx));
        let has_stats = score.is_some()
            || hltb_hours.is_some()
            || loading_hltb
            || playtime_text.is_some()
            || compat_pill.is_some();
        let playtime_color = legible(theme.chart_5, &[c.bg], ICON_CONTRAST, cx);
        let mut tag_pills = collect_tag_pills(winner, extra);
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
        let synopsis = raw_synopsis(winner, extra).and_then(clean_synopsis);
        let has_synopsis = synopsis.is_some();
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
                    .text_color(c.fg)
                    .text_ellipsis()
                    .line_clamp(2)
                    .child(winner.title.clone()),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(c.muted)
                    .when_some(StoreLogo::of_runner(&winner.runner()), |row, logo| {
                        row.child(logo.icon().size(px(13.)).text_color(c.fg.opacity(0.82)))
                    })
                    .child(div().min_w_0().truncate().child(meta_parts.join(" · "))),
            )
            .when(has_stats, |el| {
                el.child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .when_some(score, |row, s| {
                            let col = if s >= 75 {
                                c.success
                            } else if s >= 50 {
                                c.warning
                            } else {
                                c.muted
                            };
                            row.child(stat_pill(
                                IconName::Star,
                                col,
                                t_args("library.shuffle.score", &[("score", &s.to_string())]),
                                cx,
                            ))
                        })
                        .when_some(hltb_hours, |row, hours| {
                            let label =
                                t_args("library.shuffle.hltb", &[("hours", &hours.to_string())]);
                            row.child(
                                pill_div(label, PillTone::Info, Some(IconName::Timer), true, cx)
                                    .id("shuffle-hltb-pill")
                                    .debug_selector(|| "shuffle-hltb-pill".into())
                                    .when_some(hltb_tip.clone(), |el, tip| {
                                        el.tooltip(move |w, cx| {
                                            Tooltip::new(tip.clone()).build(w, cx)
                                        })
                                    }),
                            )
                        })
                        .when(loading_hltb, |row| {
                            row.child(Placeholder::default().h_5().w(rems(4.8)).rounded_full())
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
                        .children(tag_pills.into_iter().map(|tag| Pill::neutral(tag.into()))),
                )
            })
            .when_some(synopsis, |el, text| {
                el.child(
                    div()
                        .debug_selector(|| "shuffle-synopsis".into())
                        .pt_0p5()
                        .text_sm()
                        .text_color(c.fg.opacity(0.88))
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
                        .child(Placeholder::default().h_3().w_full())
                        .child(Placeholder::default().h_3().w(rems(14.))),
                )
            })
            .into_any_element()
    }
}

fn stat_pill(
    icon: IconName,
    icon_color: gpui_kit::Hsla,
    label: SharedString,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    h_flex()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(c.secondary.opacity(0.72))
        .border_1()
        .border_color(c.hairline)
        .items_center()
        .font_family(cx.theme().mono_font_family.clone())
        .text_xs()
        .font_semibold()
        .text_color(c.fg)
        .child(Icon::new(icon).xsmall().text_color(icon_color))
        .child(label)
        .into_any_element()
}

impl Render for ShuffleDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (c, theme) = (UiColors::of(cx), cx.theme());
        let (radius, is_dark) = (theme.radius_lg, theme.mode.is_dark());
        let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);
        let (landed, winner) = (self.landed, self.winner.clone());
        let winner_id = winner.id();
        let missing =
            winner.is_installed && crate::view::remove::is_game_unavailable(&winner_id, cx);
        let primary_action = shuffle_primary_action(&winner, missing);
        let minutes = models(cx).library.read(cx).playtime_minutes(&winner_id);
        let hero_art = if landed {
            winner.hero_art()
        } else {
            self.shown.hero_art()
        }
        .map(str::to_owned);
        let kicker_text = if landed {
            t(self
                .landed_kicker
                .unwrap_or_else(|| pick_kicker_key(&winner, self.extra.as_ref(), self.spin_count)))
        } else {
            t("library.shuffle.shuffling")
        };
        let right_column = if landed {
            self.render_landed_info(&winner, missing, minutes, kicker_text, active_fg, cx)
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
                        .text_color(c.muted)
                        .text_ellipsis()
                        .line_clamp(2)
                        .child(self.shown.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted.opacity(0.75))
                        .truncate()
                        .child(self.shown.runner_ref().store_name().to_string()),
                )
                .into_any_element()
        };

        let fav = models(cx).library.read(cx).is_favourite(&winner_id);
        let (fav_id, cover_open_id, action_id, open_id) = (
            winner_id.clone(),
            winner_id.clone(),
            winner_id.clone(),
            winner_id,
        );
        let footer = h_flex()
            .w_full()
            .min_h(rems(2.5))
            .pt_3()
            .border_t_1()
            .border_color(c.hairline)
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .child(
                outline_btn(
                    "shuffle-again",
                    t("library.shuffle.again"),
                    cx.listener(|this, _, w, cx| {
                        this.focus.focus(w, cx);
                        this.reshuffle(w, cx);
                    }),
                )
                .with_icon(IconName::Dices)
                .with_size(Size::Medium)
                .with_tip(t("library.shuffle.again_hint"))
                .with_debug("shuffle-again"),
            )
            .child(h_flex().items_center().gap_2().when(landed, |el| {
                let fav_btn = Button::new("shuffle-favourite")
                    .outline()
                    .rounded_full()
                    .icon(if fav {
                        Icon::new(IconName::StarFill).text_color(c.warn_fg)
                    } else {
                        Icon::new(IconName::Star)
                    })
                    .tooltip(if fav {
                        t("library.command.remove_favourite")
                    } else {
                        t("library.command.add_favourite")
                    })
                    .when(fav, |b| {
                        b.bg(c.warning.opacity(0.16))
                            .border_color(c.warning.opacity(0.55))
                    })
                    .on_click(move |_, _, cx| {
                        let (b, id, next) = (backend(cx), fav_id.clone(), !fav);
                        irori_ui::state::run_infallible(cx, async move {
                            b.userdata.set_favourite(&id, next);
                        })
                        .detach();
                    });
                let open_btn = primary_btn(
                    "shuffle-open",
                    t("library.command.open_page"),
                    move |_, w, cx| {
                        w.close_dialog(cx);
                        navigate(Route::Game(open_id.clone()), cx);
                    },
                )
                .with_variant(if primary_action.is_some() {
                    CapsuleBtnVariant::Ghost
                } else {
                    CapsuleBtnVariant::Primary
                })
                .with_icon(IconName::ExternalLink)
                .with_size(Size::Medium)
                .with_debug("shuffle-open");
                el.child(fav_btn)
                    .child(open_btn)
                    .when_some(primary_action, |el, action| {
                        let (icon, label) = match action {
                            ShufflePrimary::Play => (IconName::Play, t("library.command.play")),
                            ShufflePrimary::Install => {
                                (IconName::Download, t("library.command.install"))
                            }
                        };
                        let btn = primary_btn("shuffle-primary", label, move |_, w, cx| {
                            w.close_dialog(cx);
                            let id = action_id.clone();
                            w.defer(cx, move |w, cx| match action {
                                ShufflePrimary::Play => irori_ui::hooks::play_game(id, w, cx),
                                ShufflePrimary::Install => irori_ui::hooks::install_game(id, w, cx),
                            });
                        })
                        .with_icon(icon)
                        .with_size(Size::Medium)
                        .with_debug("shuffle-primary");
                        el.child(
                            div()
                                .rounded_full()
                                .shadow(vec![BoxShadow {
                                    color: c.primary.opacity(0.35),
                                    offset: point(px(0.), px(4.)),
                                    blur_radius: px(16.),
                                    spread_radius: px(-2.),
                                    inset: false,
                                }])
                                .child(btn),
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
                    .bg(gpui_kit::white().opacity(if is_dark { 0.10 } else { 0.50 })),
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
                                    .border_color(if is_dark {
                                        gpui_kit::white().opacity(0.12)
                                    } else {
                                        gpui_kit::black().opacity(0.08)
                                    })
                                    .when(landed, |el| {
                                        el.shadow(vec![BoxShadow {
                                            color: c.primary.opacity(0.45),
                                            offset: point(px(0.), px(12.)),
                                            blur_radius: px(32.),
                                            spread_radius: px(-6.),
                                            inset: false,
                                        }])
                                        .cursor_pointer()
                                        .hover(move |s| s.border_color(c.primary.opacity(0.85)))
                                        .on_click(
                                            move |_, w, cx| {
                                                w.close_dialog(cx);
                                                navigate(Route::Game(cover_open_id.clone()), cx);
                                            },
                                        )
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
                    .bg(c.secondary.opacity(0.72))
                    .border_1()
                    .border_color(hairline_strong(cx))
                    .child(
                        icon_btn(
                            "shuffle-mute",
                            if self.muted {
                                IconName::VolumeX
                            } else {
                                IconName::Volume2
                            },
                            if self.muted {
                                t("library.shuffle.unmute")
                            } else {
                                t("library.shuffle.mute")
                            },
                            cx.listener(|this, _, _, cx| this.toggle_mute(cx)),
                        )
                        .with_size(Size::XSmall)
                        .with_debug("shuffle-mute"),
                    )
                    .child(
                        icon_btn(
                            "shuffle-close",
                            IconName::X,
                            t("library.shuffle.close"),
                            |_, w, cx| {
                                stop_shuffle_sfx();
                                w.close_dialog(cx);
                            },
                        )
                        .with_size(Size::XSmall)
                        .with_debug("shuffle-close"),
                    ),
            )
    }
}

pub fn open_shuffle_dialog(window: &mut Window, cx: &mut App) {
    let Some((pool, winner)) = crate::random::pick_for_shuffle(cx) else {
        window.push_notification(
            Notification::info(t("library.random.empty")).title(t("library.random.title")),
            cx,
        );
        return;
    };
    let view = cx.new(|cx| ShuffleDialog::new(pool, winner, window, cx));
    let (width, focus) = (
        clamped_modal_width(38.0, window),
        std::cell::Cell::new(true),
    );
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        if focus.replace(false) {
            view.read(cx).focus.clone().focus(window, cx);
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
