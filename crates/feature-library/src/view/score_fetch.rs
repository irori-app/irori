//! Local cache harvesting and discreet 1-click bulk fetching for
//! provider-specific review scores (Metacritic, OpenCritic, IGDB).

use std::collections::HashSet;
use std::sync::Arc;

use futures::StreamExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Task, div, rems,
};
use irori_core::process::CancellationToken;
use irori_core::settings::LibraryLayout;
use irori_core::{GameId, GameInfo};
use irori_services::{LibrarySort, ScoreProvider};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::gliding_progress;

use super::LibraryView;
use crate::filter::ViewFilter;

/// Minimum missing-score count before the load banner adds an approximate
/// duration estimate (~0.5 s per game, rounded to minutes, minimum 1 min).
const ESTIMATE_MIN_GAMES: usize = 40;

/// Iterate over `games` that lack a score for `provider` and have not already
/// been attempted for `provider` in this session (zero `Vec` allocation).
fn missing_score_iter<'a>(
    library: &'a irori_services::LibrarySnapshot,
    games: &'a [Arc<GameInfo>],
    attempted: &'a HashSet<(GameId, ScoreProvider)>,
    provider: ScoreProvider,
) -> impl Iterator<Item = &'a Arc<GameInfo>> {
    games.iter().filter(move |g| {
        provider.score_in(library, g).is_none()
            && (attempted.is_empty() || !attempted.contains(&(g.id(), provider)))
    })
}

/// Count games in `games` missing `provider`'s score without allocating a `Vec`.
fn missing_score_count_in(
    library: &irori_services::LibrarySnapshot,
    games: &[Arc<GameInfo>],
    attempted: &HashSet<(GameId, ScoreProvider)>,
    provider: ScoreProvider,
) -> usize {
    missing_score_iter(library, games, attempted, provider).count()
}

/// Collect games in `games` missing `provider`'s score.
fn missing_score_games_in(
    library: &irori_services::LibrarySnapshot,
    games: &[Arc<GameInfo>],
    attempted: &HashSet<(GameId, ScoreProvider)>,
    provider: ScoreProvider,
) -> Vec<Arc<GameInfo>> {
    missing_score_iter(library, games, attempted, provider)
        .cloned()
        .collect()
}

/// Approximate duration in minutes for fetching `missing` games (~0.5 s per
/// game, rounded to the nearest minute, minimum 1 min) when
/// `missing >= ESTIMATE_MIN_GAMES`.
pub(super) fn estimate_fetch_minutes(missing: usize) -> Option<usize> {
    if missing < ESTIMATE_MIN_GAMES {
        return None;
    }
    Some((missing.saturating_add(60) / 120).max(1))
}

/// Format the idle score-fetch banner text for `provider` and `missing`.
pub(super) fn score_fetch_banner_text_for(provider: ScoreProvider, missing: usize) -> SharedString {
    if !provider.is_default() {
        return score_fetch_banner_text(provider.brand_name(), missing);
    }
    if missing == 1 {
        t("library.scores.load_any_one")
    } else if let Some(minutes) = estimate_fetch_minutes(missing) {
        t_args(
            "library.scores.load_any_other_estimated",
            &[
                ("count", &missing.to_string()),
                ("minutes", &minutes.to_string()),
            ],
        )
    } else {
        t_args(
            "library.scores.load_any_other",
            &[("count", &missing.to_string())],
        )
    }
}

/// Format the idle score-fetch banner text for `provider_name` and `missing`.
pub(super) fn score_fetch_banner_text(provider_name: &str, missing: usize) -> SharedString {
    if missing == 1 {
        t_args(
            "library.scores.load_banner_one",
            &[("provider", provider_name)],
        )
    } else if let Some(minutes) = estimate_fetch_minutes(missing) {
        t_args(
            "library.scores.load_banner_other_estimated",
            &[
                ("provider", provider_name),
                ("count", &missing.to_string()),
                ("minutes", &minutes.to_string()),
            ],
        )
    } else {
        t_args(
            "library.scores.load_banner_other",
            &[("provider", provider_name), ("count", &missing.to_string())],
        )
    }
}

/// Owns an in-flight bulk score fetch and cancels its `CancellationToken` on
/// drop (when cancelled by the user, when switching sort/provider, or when the
/// library view closes).
pub(super) struct ScoreFetchGuard {
    pub(super) provider: ScoreProvider,
    pub(super) fetched: usize,
    pub(super) total: usize,
    cancel: CancellationToken,
    _task: Task<()>,
}

impl Drop for ScoreFetchGuard {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl LibraryView {
    /// Whether review scores are currently surfaced (sorting by score or
    /// displaying the Score column in List view).
    pub(super) fn shows_scores(&self, filter: &ViewFilter) -> bool {
        filter.sort == LibrarySort::Score
            || (self.layout == LibraryLayout::List && self.ui_prefs.library_list_columns.score)
    }

    /// React to sort, provider, layout, or list-column changes: cancel any
    /// stale bulk fetch and trigger an instant disk-only cache harvest when
    /// review scores are surfaced.
    pub(super) fn on_score_sort_changed(&mut self, cx: &mut Context<Self>) {
        let filter = self.filters.read(cx).filter().clone();
        let provider = filter.score_provider;
        let visible = self.shows_scores(&filter);
        if let Some(active) = &self.score_fetch
            && (!visible || active.provider != provider)
        {
            self.score_fetch = None;
        }
        if visible {
            self.harvest_local_scores(cx);
        }
    }

    /// Harvest already-cached scores from local disk caches off the UI thread
    /// (zero network calls).
    pub(super) fn harvest_local_scores(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let io_task =
            irori_ui::state::run_infallible(cx, async move { b.harvest_cached_scores().await });
        let ui_task = cx.spawn(async move |this, cx| {
            let changed = io_task.await.unwrap_or(0);
            this.update(cx, |this, cx| {
                this.score_harvest_task = None;
                if changed > 0 {
                    cx.notify();
                }
            })
            .ok();
        });
        self.score_harvest_task = Some(ui_task);
    }

    /// Count of visible games that lack a score for `provider` and have not
    /// already been attempted for `provider` in this session (zero `Vec`
    /// allocation).
    pub(super) fn missing_score_count(&self, provider: ScoreProvider, cx: &App) -> usize {
        let lib = irori_ui::models(cx).library.read(cx);
        missing_score_count_in(
            &lib.snapshot,
            &self.frame.games,
            &self.score_fetch_attempted,
            provider,
        )
    }

    /// Games currently shown that lack a score for `provider` and have not
    /// already been attempted for `provider` in this session.
    pub(super) fn missing_score_games(
        &self,
        provider: ScoreProvider,
        cx: &App,
    ) -> Vec<Arc<GameInfo>> {
        let lib = irori_ui::models(cx).library.read(cx);
        missing_score_games_in(
            &lib.snapshot,
            &self.frame.games,
            &self.score_fetch_attempted,
            provider,
        )
    }

    /// Start a polite, rate-limited, cancellable bulk fetch for visible games
    /// missing `provider`'s score.
    pub(super) fn start_score_fetch(&mut self, provider: ScoreProvider, cx: &mut Context<Self>) {
        if backend(cx).working_offline() {
            return;
        }
        let games = self.missing_score_games(provider, cx);
        if games.is_empty() {
            return;
        }
        let total = games.len();
        let cancel = CancellationToken::new();
        let cancel_bg = cancel.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let b = backend(cx);
        let io_task = irori_ui::state::run_infallible(cx, async move {
            b.fetch_missing_scores(provider, games, cancel_bg, move |progress| {
                let _ = tx.unbounded_send(progress);
            })
            .await
        });
        let ui_task = cx.spawn(async move |this, cx| {
            while let Some(progress) = rx.next().await {
                let keep_going = this
                    .update(cx, |this, cx| {
                        if let Some(active) = &mut this.score_fetch
                            && active.provider == provider
                        {
                            active.fetched = progress.fetched;
                            active.total = progress.total;
                            cx.notify();
                            return true;
                        }
                        false
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
            let report = io_task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                for id in report.attempted_ids {
                    this.score_fetch_attempted.insert((id, provider));
                }
                if this
                    .score_fetch
                    .as_ref()
                    .is_some_and(|a| a.provider == provider)
                {
                    this.score_fetch = None;
                }
                cx.notify();
            })
            .ok();
        });
        self.score_fetch = Some(ScoreFetchGuard {
            provider,
            fetched: 0,
            total,
            cancel,
            _task: ui_task,
        });
        cx.notify();
    }

    /// Cancel an active bulk score fetch immediately.
    pub(super) fn cancel_score_fetch(&mut self, cx: &mut Context<Self>) {
        if self.score_fetch.take().is_some() {
            cx.notify();
        }
    }

    /// Discreet 1-click banner offered when review scores are shown (sorting by
    /// score or viewing the List view's Score column) and some visible games
    /// lack a score.
    pub(super) fn render_score_fetch_banner(
        &self,
        filter: &ViewFilter,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.shows_scores(filter) {
            return None;
        }
        let provider = filter.score_provider;
        if backend(cx).working_offline() {
            return None;
        }

        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let bg = theme
            .secondary
            .opacity(if theme.mode.is_dark() { 0.34 } else { 0.55 });
        let border = irori_ui::surface::hairline_color(cx);
        let provider_name = provider.brand_name();

        if let Some(active) = self.score_fetch.as_ref().filter(|a| a.provider == provider) {
            let pct = if active.total > 0 {
                Some((active.fetched as f32 / active.total as f32) * 100.0)
            } else {
                None
            };
            let label = if provider.is_default() {
                t_args(
                    "library.scores.loading_any_progress",
                    &[
                        ("fetched", &active.fetched.to_string()),
                        ("total", &active.total.to_string()),
                    ],
                )
            } else {
                t_args(
                    "library.scores.loading_progress",
                    &[
                        ("provider", provider_name),
                        ("fetched", &active.fetched.to_string()),
                        ("total", &active.total.to_string()),
                    ],
                )
            };
            return Some(
                h_flex()
                    .id("library-score-fetch-banner")
                    .debug_selector(|| "library-score-fetch-banner".into())
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .gap_2p5()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .rounded(rems(0.7))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(Spinner::new().xsmall())
                            .child(div().text_xs().text_color(muted).truncate().child(label))
                            .child(div().w(rems(7.5)).flex_shrink_0().child(gliding_progress(
                                ElementId::Name("library-scores-progress".into()),
                                pct,
                            ))),
                    )
                    .child(
                        Button::new("library-scores-cancel")
                            .debug_selector(|| "library-scores-cancel".into())
                            .xsmall()
                            .ghost()
                            .rounded_full()
                            .icon(IconName::X)
                            .label(t("library.common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_score_fetch(cx))),
                    )
                    .into_any_element(),
            );
        }

        let missing = self.missing_score_count(provider, cx);
        if missing == 0 {
            return None;
        }
        let text = score_fetch_banner_text_for(provider, missing);
        Some(
            h_flex()
                .id("library-score-fetch-banner")
                .debug_selector(|| "library-score-fetch-banner".into())
                .w_full()
                .px_3()
                .py_1p5()
                .gap_2p5()
                .items_center()
                .justify_between()
                .flex_wrap()
                .rounded(rems(0.7))
                .bg(bg)
                .border_1()
                .border_color(border)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(IconName::Star).xsmall().text_color(muted))
                        .child(div().text_xs().text_color(muted).truncate().child(text)),
                )
                .child(
                    Button::new("library-scores-load")
                        .debug_selector(|| "library-scores-load".into())
                        .xsmall()
                        .outline()
                        .rounded_full()
                        .icon(IconName::Download)
                        .label(t("library.scores.load_button"))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.start_score_fetch(provider, cx)),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use irori_core::{ReviewScores, Runner};

    use super::*;

    fn game_with_scores(app: &str, scores: ReviewScores) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            runner: Some(Runner::Gog),
            app_name: app.into(),
            title: app.into(),
            scores,
            ..Default::default()
        })
    }

    #[test]
    fn missing_score_count_matches_missing_score_games_len() {
        let g1 = game_with_scores(
            "g1",
            ReviewScores {
                metacritic: Some(88),
                ..Default::default()
            },
        );
        let g2 = game_with_scores(
            "g2",
            ReviewScores {
                opencritic: Some(91),
                ..Default::default()
            },
        );
        let g3 = game_with_scores("g3", ReviewScores::default());
        let g4 = game_with_scores(
            "g4",
            ReviewScores {
                metacritic: Some(80),
                opencritic: Some(82),
                igdb: Some(85),
            },
        );
        let games = vec![g1, g2.clone(), g3.clone(), g4];
        let lib = irori_services::LibrarySnapshot::default();
        let mut attempted = HashSet::new();

        for provider in ScoreProvider::ALL {
            assert_eq!(
                missing_score_count_in(&lib, &games, &attempted, provider),
                missing_score_games_in(&lib, &games, &attempted, provider).len(),
                "mismatch for {provider:?} before attempts"
            );
        }
        assert_eq!(
            missing_score_count_in(&lib, &games, &attempted, ScoreProvider::Default),
            1
        );
        assert_eq!(
            missing_score_count_in(&lib, &games, &attempted, ScoreProvider::Metacritic),
            2
        );
        assert_eq!(
            missing_score_count_in(&lib, &games, &attempted, ScoreProvider::OpenCritic),
            2
        );
        assert_eq!(
            missing_score_count_in(&lib, &games, &attempted, ScoreProvider::Igdb),
            3
        );

        // Marking a game as attempted for Metacritic hides it for Metacritic only.
        attempted.insert((g2.id(), ScoreProvider::Metacritic));
        attempted.insert((g3.id(), ScoreProvider::OpenCritic));
        for provider in ScoreProvider::ALL {
            assert_eq!(
                missing_score_count_in(&lib, &games, &attempted, provider),
                missing_score_games_in(&lib, &games, &attempted, provider).len(),
                "mismatch for {provider:?} after attempts"
            );
        }
        assert_eq!(
            missing_score_count_in(&lib, &games, &attempted, ScoreProvider::Metacritic),
            1
        );
        assert_eq!(
            missing_score_count_in(&lib, &games, &attempted, ScoreProvider::OpenCritic),
            1
        );
        assert_eq!(
            missing_score_count_in(&lib, &games, &attempted, ScoreProvider::Igdb),
            3
        );
    }

    #[test]
    fn score_fetch_banner_text_formats_duration_estimate_from_threshold() {
        crate::i18n::register();

        assert_eq!(estimate_fetch_minutes(0), None);
        assert_eq!(estimate_fetch_minutes(1), None);
        assert_eq!(estimate_fetch_minutes(39), None);
        assert_eq!(estimate_fetch_minutes(40), Some(1));
        assert_eq!(estimate_fetch_minutes(60), Some(1));
        assert_eq!(estimate_fetch_minutes(120), Some(1));
        assert_eq!(estimate_fetch_minutes(179), Some(1));
        assert_eq!(estimate_fetch_minutes(180), Some(2));
        assert_eq!(estimate_fetch_minutes(300), Some(3));

        let one = score_fetch_banner_text("Metacritic", 1);
        assert_eq!(one.as_ref(), "Load missing Metacritic scores (1 game)");

        let under = score_fetch_banner_text("Metacritic", 39);
        assert_eq!(under.as_ref(), "Load missing Metacritic scores (39 games)");

        let at_threshold = score_fetch_banner_text("Metacritic", 40);
        assert_eq!(
            at_threshold.as_ref(),
            "Load missing Metacritic scores (40 games, ~1 min)"
        );

        let one_min = score_fetch_banner_text("Metacritic", 120);
        assert_eq!(
            one_min.as_ref(),
            "Load missing Metacritic scores (120 games, ~1 min)"
        );

        let two_min = score_fetch_banner_text("OpenCritic", 180);
        assert_eq!(
            two_min.as_ref(),
            "Load missing OpenCritic scores (180 games, ~2 min)"
        );

        for text in [&one, &under, &at_threshold, &one_min, &two_min] {
            assert!(!text.contains('\u{2014}'), "unexpected em dash in {text}");
            assert!(!text.contains('\u{2013}'), "unexpected en dash in {text}");
        }
    }
}
