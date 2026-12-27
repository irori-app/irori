//! Achievements Showcase Bento section of the Overview tab.

use chrono::{Local, NaiveDate, TimeZone as _};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::GameId;
use irori_services::{AchievementTotals, LibrarySnapshot, Unlock};
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone, SectionTitle, art_img, inline_empty_state};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, caption, panel};
use irori_ui::surface::{hover_wash, surface_inset};
use irori_ui::{backend, models};

use super::hero::{
    RingSpec, between, hairline_btn, label_stack, muted_xs, progress_ring, row_mid, trunc,
};
use super::model::game_id;
use super::{StatsView, spawn_load, text};

const RECENT: usize = 6;

fn day_start(day: NaiveDate) -> i64 {
    day.and_hms_opt(0, 0, 0)
        .and_then(|t| Local.from_local_datetime(&t).earliest())
        .map_or(0, |t| t.timestamp())
}

fn game_of(key: &str, library: &LibrarySnapshot) -> Option<GameId> {
    game_id(key).filter(|id| library.get(id).is_some())
}

fn game_and_title(key: &str, library: &LibrarySnapshot) -> (Option<GameId>, String) {
    let game = game_of(key, library);
    let title = game
        .as_ref()
        .and_then(|g| library.get(g))
        .map(|g| g.title.clone())
        .unwrap_or_default();
    (game, title)
}

fn bind_game_sheet(
    el: Stateful<Div>,
    game: Option<GameId>,
    hover_bg: Hsla,
    cx: &mut Context<StatsView>,
) -> Stateful<Div> {
    el.when_some(game, |d, id| {
        d.keyboard_focusable(cx)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(
                cx.listener(move |this, _, window, cx| {
                    this.open_game_sheet(id.clone(), window, cx)
                }),
            )
    })
}

impl StatsView {
    pub(super) fn reload_achievements(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        spawn_load(
            cx,
            async move { b.achievement_index().await },
            |this, index, cx| {
                this.achievements = Some(index);
                let snapshot = models(cx).library.read(cx).snapshot.clone();
                this.recompute_overview_achievements(&snapshot, Self::today());
                cx.notify();
            },
        );
    }

    fn scan_achievements(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.achievements_scanning {
            return;
        }
        let files = backend(cx).settings.app().file_achievements;
        let l = models(cx).library.read(cx);
        let history = self.history.as_ref();
        let ids: Vec<GameId> = l
            .snapshot
            .all_games()
            .filter(|g| files || g.runner() != irori_core::Runner::Sideload)
            .map(|g| g.id())
            .filter(|id| {
                l.user
                    .playtime
                    .get(&id.key())
                    .is_some_and(|p| p.total_minutes > 0)
                    || history.is_some_and(|h| h.first_session.contains_key(id))
            })
            .collect();
        self.achievements_scanning = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            (b.scan_achievements(ids).await, b.achievement_index().await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.achievements_scanning = false;
                if let Some((found, index)) = result {
                    this.achievements = Some(index);
                    let snapshot = models(cx).library.read(cx).snapshot.clone();
                    this.recompute_overview_achievements(&snapshot, Self::today());
                    window.push_notification(
                        gpui_kit::component::notification::Notification::success(text::count(
                            "library.stats.achievements.scanned_one",
                            "library.stats.achievements.scanned_other",
                            found as u64,
                        )),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn recompute_overview_achievements(
        &mut self,
        library: &LibrarySnapshot,
        today: NaiveDate,
    ) {
        let Some(index) = self.achievements.as_ref() else {
            self.overview_ach_count = 0;
            self.overview_ach_totals = AchievementTotals::default();
            return;
        };
        self.overview_ach_count = self.overview.as_ref().map_or(0, |o| {
            index.unlocked_between(
                |k| game_of(k, library).is_some(),
                day_start(o.period.start),
                day_start(o.period.end(today)),
            )
        });
        self.overview_ach_totals = index.totals(|k| game_of(k, library).is_some(), RECENT);
    }

    pub(super) fn cached_period_achievements_summary(&self) -> Option<SharedString> {
        (self.overview_ach_count > 0).then(|| {
            text::count(
                "library.stats.overview.achievements_one",
                "library.stats.overview.achievements_other",
                self.overview_ach_count as u64,
            )
        })
    }

    pub(super) fn render_achievements_section(
        &self,
        library: &LibrarySnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let totals = &self.overview_ach_totals;
        let scanning = self.achievements_scanning;
        let check = hairline_btn(
            "stats-achievements-scan",
            IconName::RefreshCw,
            t("library.stats.achievements.scan"),
            None,
            cx,
        )
        .loading(scanning)
        .disabled(scanning)
        .on_click(cx.listener(|this, _, window, cx| this.scan_achievements(window, cx)));
        let header = SectionTitle::new(t("library.stats.achievements.title")).trailing(check);
        if totals.games == 0 {
            return panel(cx)
                .gap_3()
                .child(header)
                .child(inline_empty_state(
                    IconName::Trophy,
                    t("library.stats.achievements.none"),
                    None,
                    cx,
                ))
                .into_any_element();
        }
        let icon_px = f32::from((window.rem_size() * 2.75 * window.scale_factor()).ceil()) as u32;
        let rarest = totals
            .rarest
            .as_ref()
            .map(|(k, u)| self.render_rarest_spotlight(k, u, icon_px, library, cx));
        let recent: Vec<AnyElement> = totals
            .recent
            .iter()
            .enumerate()
            .map(|(ix, (k, u))| {
                self.render_recent_tile(
                    format!("stats-unlock-{ix}").into(),
                    k,
                    u,
                    icon_px,
                    library,
                    cx,
                )
            })
            .collect();
        panel(cx)
            .gap_4()
            .child(header)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_3()
                    .child(self.render_summary_card(totals, cx))
                    .children(rarest)
                    .when(!recent.is_empty(), |row| {
                        row.child(
                            v_flex()
                                .flex_grow(6.)
                                .flex_basis(rems(24.))
                                .min_w(rems(20.))
                                .gap_2()
                                .child(caption(t("library.stats.achievements.recent"), cx))
                                .child(div().grid().grid_cols(2).gap_2().children(recent)),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_summary_card(&self, totals: &AchievementTotals, cx: &Context<Self>) -> AnyElement {
        let th = cx.theme();
        let mono = th.mono_font_family.clone();
        let percent = if totals.total == 0 {
            0.0
        } else {
            totals.known_unlocked as f32 / totals.total as f32 * 100.0
        };
        let pct_round = percent.round() as u32;
        let ring = progress_ring(
            RingSpec {
                id: "stats-achievements-ring",
                size_rem: 5.25,
                color: th.chart_2,
                percent,
                a11y: t_args(
                    "library.stats.achievements.completion",
                    &[("percent", &pct_round.to_string())],
                ),
                top: div()
                    .text_lg()
                    .font_extrabold()
                    .child(format!("{pct_round}%"))
                    .into_any_element(),
                bottom: t("library.stats.achievements.done"),
            },
            cx,
        );
        let mut stat_items = vec![
            (
                totals.unlocked.to_string(),
                if totals.partial_games > 0 {
                    text::count_word(
                        "library.year.achievements.unlocked_one",
                        "library.year.achievements.unlocked_other",
                        totals.unlocked as u64,
                    )
                } else {
                    t_args(
                        "library.stats.achievements.unlocked_of",
                        &[("total", &totals.total.to_string())],
                    )
                },
            ),
            (
                totals.perfect.to_string(),
                text::count_word(
                    "library.stats.achievements.perfect_one",
                    "library.stats.achievements.perfect_other",
                    totals.perfect as u64,
                ),
            ),
            (
                totals.games.to_string(),
                text::count_word(
                    "library.stats.achievements.games_one",
                    "library.stats.achievements.games_other",
                    totals.games as u64,
                ),
            ),
        ];
        if totals.points > 0 {
            stat_items.push((
                totals.points.to_string(),
                t("library.stats.achievements.points"),
            ));
        }
        if totals.hardcore > 0 {
            stat_items.push((
                totals.hardcore.to_string(),
                t("library.stats.achievements.hardcore"),
            ));
        }
        surface_inset(cx)
            .flex()
            .flex_row()
            .flex_grow(3.5)
            .flex_basis(rems(17.))
            .min_w(rems(15.))
            .p_3p5()
            .gap_4()
            .items_center()
            .when(totals.total > 0, |d| d.child(ring))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .flex_wrap()
                    .gap_x_4()
                    .gap_y_2()
                    .children(stat_items.into_iter().map(|(value, label)| {
                        v_flex()
                            .min_w(rems(5.2))
                            .gap_0p5()
                            .child(
                                trunc(value)
                                    .font_family(mono.clone())
                                    .text_base()
                                    .font_bold(),
                            )
                            .child(muted_xs(label, cx))
                    })),
            )
            .into_any_element()
    }

    fn achievement_icon(
        &self,
        icon_url: &str,
        icon_px: u32,
        size_rem: f32,
        accent: Option<Hsla>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let image = (!icon_url.is_empty())
            .then(|| art_img(icon_url, icon_px, true, cx))
            .flatten();
        let (bg, border, fg) = match accent {
            Some(a) => (a.opacity(0.14), Some(a.opacity(0.32)), c.warn_fg),
            None => (c.muted_bg, None, c.muted),
        };
        div()
            .size(rems(size_rem))
            .flex_shrink_0()
            .rounded(cx.theme().radius)
            .overflow_hidden()
            .bg(bg)
            .when_some(border, |d, b| d.border_1().border_color(b))
            .map(|d| match image {
                Some(img) => d.child(
                    img.image_cache(&self.images)
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                ),
                None => d.flex().items_center().justify_center().child(
                    Icon::new(IconName::Trophy)
                        .with_size(if accent.is_some() {
                            Size::Small
                        } else {
                            Size::XSmall
                        })
                        .text_color(fg),
                ),
            })
            .into_any_element()
    }

    fn render_rarest_spotlight(
        &self,
        key: &str,
        u: &Unlock,
        icon_px: u32,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (game, title) = game_and_title(key, library);
        let c = UiColors::of(cx);
        let rarity_pill = (u.rarity > 0.0).then(|| {
            Pill::tonal(
                t_args(
                    "library.stats.achievements.rarity",
                    &[("percent", &format!("{:.1}", u.rarity))],
                ),
                PillTone::Warning,
            )
            .mono()
        });
        let card = v_flex()
            .id("stats-rarest")
            .flex_grow(3.)
            .flex_basis(rems(15.))
            .min_w(rems(14.))
            .justify_between()
            .gap_3()
            .p_3p5()
            .rounded(cx.theme().radius)
            .bg(c.warning.opacity(0.08))
            .border_1()
            .border_color(c.warning.opacity(0.28))
            .child(between(
                caption(t("library.stats.achievements.rarest"), cx).text_color(c.warn_fg),
                h_flex().children(rarity_pill),
            ))
            .child(
                row_mid(0.75)
                    .w_full()
                    .min_w_0()
                    .child(self.achievement_icon(&u.icon, icon_px, 3.0, Some(c.warning), cx))
                    .child(label_stack(
                        div()
                            .text_sm()
                            .font_semibold()
                            .line_clamp(2)
                            .child(u.name.clone()),
                        (!title.is_empty()).then(|| muted_xs(title, cx).into_any_element()),
                    )),
            );
        bind_game_sheet(card, game, c.warning.opacity(0.14), cx).into_any_element()
    }

    fn render_recent_tile(
        &self,
        id: SharedString,
        key: &str,
        u: &Unlock,
        icon_px: u32,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (game, title) = game_and_title(key, library);
        let when = irori_core::util::parse_rfc3339(&u.at)
            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
            .map(|d| text::short_date(d.with_timezone(&Local).date_naive()))
            .unwrap_or_default();
        let sub = if title.is_empty() {
            when
        } else {
            t_args(
                "library.stats.achievements.in_game",
                &[("title", &title), ("when", &when)],
            )
        };
        let tile = surface_inset(cx)
            .id(id)
            .flex()
            .flex_row()
            .min_w_0()
            .p_2()
            .gap_2p5()
            .items_center()
            .child(self.achievement_icon(&u.icon, icon_px, 2.25, None, cx))
            .child(label_stack(
                trunc(u.name.clone()).text_xs().font_semibold(),
                Some(muted_xs(sub, cx).into_any_element()),
            ));
        bind_game_sheet(tile, game, hover_wash(cx), cx).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_start_at_local_midnight() {
        let day = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        let next = NaiveDate::from_ymd_opt(2024, 3, 2).unwrap();
        let span = day_start(next) - day_start(day);
        // A day is 23 to 25 hours long across a clock change.
        assert!((23 * 3600..=25 * 3600).contains(&span));
    }
}
