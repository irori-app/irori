//! Compact inline backlog panel tucked under `Fill missing artwork` in
//! `Settings -> Media & metadata`.
//!
//! Hidden automatically when 0 library games are eligible. When games lack
//! artwork, offers a 1-click `Find now` trigger that transitions inline into
//! progress, an explicit review before applying, and a summary with Undo.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::{
    App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_services::{ArtworkFillKind, ArtworkFillState, ArtworkFillSummary, ArtworkReviewAction};
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::gliding_progress;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::i18n::LanguageStamp;
use crate::widgets::CAPSULE_RADIUS;

pub(crate) struct ArtworkBacklogPanel {
    language: LanguageStamp,
    summary_timer: Option<(u64, gpui_kit::Task<()>)>,
    compact_summary: bool,
    _subscriptions: Vec<Subscription>,
}

fn summary_text(s: &ArtworkFillSummary) -> SharedString {
    let filled = s.filled_games.to_string();
    let missed = s.no_match.to_string();
    let total = s.attempted.to_string();
    if s.cancelled {
        return match s.filled_games {
            0 => t("settings.art_backlog.stopped_none"),
            1 => t_args("settings.art_backlog.stopped_one", &[("total", &total)]),
            _ => t_args(
                "settings.art_backlog.stopped_other",
                &[("filled", &filled), ("total", &total)],
            ),
        };
    }
    match (s.filled_games, s.no_match) {
        (0, _) => t("settings.art_backlog.none_found"),
        (1, 0) => t("settings.art_backlog.added_one"),
        (_, 0) => t_args("settings.art_backlog.added_other", &[("filled", &filled)]),
        (1, 1) => t("settings.art_backlog.added_one_missed_one"),
        (1, _) => t_args(
            "settings.art_backlog.added_one_missed_other",
            &[("missed", &missed)],
        ),
        (_, 1) => t_args(
            "settings.art_backlog.added_other_missed_one",
            &[("filled", &filled)],
        ),
        (_, _) => t_args(
            "settings.art_backlog.added_other_missed_other",
            &[("filled", &filled), ("missed", &missed)],
        ),
    }
}

impl ArtworkBacklogPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        Self {
            language: LanguageStamp::new(),
            summary_timer: None,
            compact_summary: false,
            _subscriptions: vec![
                cx.observe(&m.library, |_, _, cx| cx.notify()),
                cx.observe(&m.accounts, |_, _, cx| cx.notify()),
                cx.observe(&m.artwork_fill, |_, _, cx| cx.notify()),
            ],
        }
    }

    pub(crate) fn has_visible_content(&self, cx: &App) -> bool {
        let b = backend(cx);
        if matches!(
            models(cx).artwork_fill.read(cx).state,
            ArtworkFillState::Review { .. }
        ) {
            return true;
        }
        if b.working_offline() || !models(cx).accounts.read(cx).online {
            return false;
        }
        match &models(cx).artwork_fill.read(cx).state {
            ArtworkFillState::Running { .. } => true,
            ArtworkFillState::Finished(s)
                if s.kind == Some(ArtworkFillKind::LibraryBacklog) && !s.undone =>
            {
                true
            }
            _ => b.metadata.missing_artwork_backlog_count() > 0,
        }
    }

    fn start_backlog(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let ids = b.metadata.games_missing_artwork();
        if !ids.is_empty() {
            b.metadata.artwork_review(ArtworkReviewAction::Search {
                ids,
                force_retry: false,
            });
        }
        cx.notify();
    }

    fn cancel_run(&mut self, cx: &mut Context<Self>) {
        backend(cx).metadata.cancel_artwork_fill();
        cx.notify();
    }

    fn undo_run(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.metadata.undo_last_artwork_fill();
        })
        .detach();
        cx.notify();
    }

    fn dismiss_summary(&mut self, cx: &mut Context<Self>) {
        backend(cx)
            .metadata
            .artwork_review(ArtworkReviewAction::DismissSummary);
        cx.notify();
    }
}

impl ArtworkBacklogPanel {
    fn collapse_summary(&mut self, state: &ArtworkFillState, cx: &mut Context<Self>) {
        // Only collapse successful runs. Dismissing the backend summary would also
        // remove it from Downloads, so keep this presentation state local.
        if let ArtworkFillState::Finished(summary) = state
            && summary.filled_games > 0
            && !summary.cancelled
            && !summary.offline
        {
            let revision = summary.revision;
            if self.summary_timer.as_ref().map(|(id, _)| *id) != Some(revision) {
                self.compact_summary = false;
                self.summary_timer = Some((
                    revision,
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(8))
                            .await;
                        if this
                            .update(cx, |this, cx| {
                                this.compact_summary = true;
                                cx.notify();
                            })
                            .is_err()
                        {
                            tracing::debug!("artwork panel closed before summary timer");
                        }
                    }),
                ));
            }
        } else {
            self.summary_timer = None;
            self.compact_summary = false;
        }
    }
}

fn review_row(revision: u64, games: usize, covers: usize, backgrounds: usize) -> gpui_kit::Div {
    use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};
    let title = t_args(
        "settings.art_backlog.review",
        &[("count", &games.to_string())],
    );
    let details = t_args(
        "settings.art_backlog.details",
        &[
            ("covers", &covers.to_string()),
            ("backgrounds", &backgrounds.to_string()),
        ],
    );
    h_flex()
        .w_full()
        .items_center()
        .flex_wrap()
        .gap_2()
        .justify_between()
        .child(
            Button::new("art-review-cancel")
                .debug_selector(|| "art-review-cancel".into())
                .ghost()
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(t("settings.common.cancel"))
                .on_click(move |_, _, cx| {
                    backend(cx)
                        .metadata
                        .artwork_review(ArtworkReviewAction::Discard(revision))
                }),
        )
        .child(
            Button::new("art-review")
                .debug_selector(|| "art-review".into())
                .primary()
                .small()
                .rounded(CAPSULE_RADIUS)
                .label(title.clone())
                .on_click(move |_, w, cx| {
                    open_confirm_dialog(
                        ConfirmDialogSpec {
                            id_prefix: "art-apply",
                            icon: IconName::Image,
                            title: title.clone(),
                            description: details.clone(),
                            confirm_label: t("settings.art_backlog.apply"),
                            danger: false,
                        },
                        move |_, cx| {
                            backend(cx)
                                .metadata
                                .artwork_review(ArtworkReviewAction::Apply(revision));
                        },
                        w,
                        cx,
                    );
                }),
        )
}

impl Render for ArtworkBacklogPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.language.changed();
        if !self.has_visible_content(cx) {
            return div().into_any_element();
        }
        let c = UiColors::of(cx);
        let state = models(cx).artwork_fill.read(cx).state.clone();
        let bg = c
            .muted_bg
            .opacity(if cx.theme().mode.is_dark() { 0.75 } else { 0.9 });

        self.collapse_summary(&state, cx);
        let row = match state {
            ArtworkFillState::Review {
                revision,
                games,
                covers,
                backgrounds,
            } => review_row(revision, games, covers, backgrounds),
            ArtworkFillState::Running {
                completed,
                total,
                kind,
                ..
            } => {
                let pct = (total > 0).then(|| (completed as f32 / total as f32) * 100.0);
                let label = t_args(
                    if kind == ArtworkFillKind::Metadata {
                        "settings.media.progress"
                    } else {
                        "settings.art_backlog.progress"
                    },
                    &[
                        ("done", &completed.to_string()),
                        ("total", &total.to_string()),
                    ],
                );
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(Spinner::new().xsmall())
                            .child(div().text_xs().text_color(c.muted).truncate().child(label))
                            .child(div().w(rems(6.5)).flex_shrink_0().child(gliding_progress(
                                ElementId::Name("settings-art-backlog-progress".into()),
                                pct,
                            ))),
                    )
                    .child(
                        Button::new("settings-art-backlog-cancel")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::X)
                            .label(t("settings.common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_run(cx))),
                    )
            }
            ArtworkFillState::Finished(summary)
                if summary.kind == Some(ArtworkFillKind::LibraryBacklog) && !summary.undone =>
            {
                let mut right = h_flex().flex_shrink_0().items_center().gap_1();
                if summary.can_undo {
                    right = right.child(
                        Button::new("settings-art-backlog-undo")
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.art_backlog.undo"))
                            .on_click(cx.listener(|this, _, _, cx| this.undo_run(cx))),
                    );
                }
                if self.compact_summary {
                    return h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("artwork-history")
                                .ghost()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::ChevronRight)
                                .label(t("settings.art_backlog.done"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.compact_summary = false;
                                    cx.notify();
                                })),
                        )
                        .child(right)
                        .into_any_element();
                }
                right = right.child(
                    Button::new("settings-art-backlog-dismiss")
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .label(t("settings.art_backlog.finish"))
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss_summary(cx))),
                );
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(Pill::tonal(
                                t("settings.art_backlog.done"),
                                if summary.filled_games > 0 {
                                    PillTone::Success
                                } else {
                                    PillTone::Neutral
                                },
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(c.muted)
                                    .truncate()
                                    .child(summary_text(&summary)),
                            ),
                    )
                    .child(right)
            }
            _ => {
                let count = backend(cx).metadata.missing_artwork_backlog_count();
                let label = if count == 1 {
                    t("settings.art_backlog.missing_one")
                } else {
                    t("settings.art_backlog.missing_other")
                };
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(Pill::tonal(count.to_string().into(), PillTone::Primary).mono())
                            .child(div().text_xs().text_color(c.muted).truncate().child(label)),
                    )
                    .child(
                        Button::new("settings-art-backlog-run")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Sparkles)
                            .label(t("settings.media.find"))
                            .tooltip(t("settings.art_backlog.find_now"))
                            .on_click(cx.listener(|this, _, _, cx| this.start_backlog(cx))),
                    )
            }
        };

        div()
            .id("settings-artwork-backlog")
            .w_full()
            .px_3()
            .py_2()
            .rounded(rems(0.6))
            .bg(bg)
            .border_1()
            .border_color(c.hairline)
            .child(row)
            .into_any_element()
    }
}

pub(crate) struct ScoreRefresh {
    _subscriptions: Vec<Subscription>,
}
impl ScoreRefresh {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        Self {
            _subscriptions: vec![
                cx.observe(&m.library, |_, _, cx| cx.notify()),
                cx.observe(&m.accounts, |_, _, cx| cx.notify()),
            ],
        }
    }
}
impl Render for ScoreRefresh {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::Disableable as _;
        let b = backend(cx);
        let progress = b.metadata.score_progress();
        let label = t("settings.scores.refresh");
        let row = h_flex().items_center().gap_2();
        if let Some((done, total)) = progress {
            let pct = (total > 0).then(|| 100.0 * done as f32 / total as f32);
            return row
                .text_xs()
                .child(div().w(rems(5.)).child(gliding_progress(
                    ElementId::Name("media-score-progress".into()),
                    pct,
                )))
                .child(t_args(
                    "settings.media.loading_any_progress",
                    &[
                        ("fetched", &done.to_string()),
                        ("total", &total.to_string()),
                    ],
                ));
        }
        row.child(
            Button::new("refresh-library-scores")
                .ghost()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RefreshCw)
                .label(label)
                .disabled(!b.is_online())
                .on_click(cx.listener(|_, _, _, cx| backend(cx).metadata.queue_scores(true))),
        )
    }
}

#[cfg(test)]
mod tests;
