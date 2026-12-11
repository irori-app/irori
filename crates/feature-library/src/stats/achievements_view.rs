//! The Achievements Showcase Bento section of the Overview tab: completion ring
//! with crisp tabular totals (unlocked, perfect games, games with achievements,
//! points, hardcore), an amber-tinted rarest unlock spotlight, and a compact
//! 2-column grid of the latest unlocks across the library. Totals come from the
//! answers stores gave so far (`irori_services::achievements`); "Check played
//! games" asks the stores of every game with playtime, one after another.

use chrono::{Local, NaiveDate, TimeZone as _};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div,
    rems,
};
use irori_core::GameId;
use irori_services::{AchievementTotals, LibrarySnapshot, Unlock};
use irori_ui::components::{SectionTitle, art_img};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, panel};
use irori_ui::surface::{hairline_color, hover_wash, surface_inset};
use irori_ui::{backend, models};

use super::StatsView;
use super::period::Period;
use super::text;

/// Latest unlocks listed in the showcase grid.
const RECENT: usize = 6;

/// Unix time of a local day's start.
fn day_start(day: NaiveDate) -> i64 {
    day.and_hms_opt(0, 0, 0)
        .and_then(|t| Local.from_local_datetime(&t).earliest())
        .map_or(0, |t| t.timestamp())
}

/// The game of a totals key, when it is still in the library.
fn game_of(key: &str, library: &LibrarySnapshot) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    let id = GameId::new(irori_core::Runner::from_id(runner)?, app);
    library.get(&id).is_some().then_some(id)
}

impl StatsView {
    /// Read the achievement totals (off the UI thread).
    pub(super) fn reload_achievements(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.achievement_index().await });
        cx.spawn(async move |this, cx| {
            if let Some(index) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.achievements = Some(index);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Ask the stores of every played game for its achievements.
    fn scan_achievements(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.achievements_scanning {
            return;
        }
        // Added games have achievements only in their files.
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
            let found = b.scan_achievements(ids).await;
            (found, b.achievement_index().await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.achievements_scanning = false;
                if let Some((found, index)) = result {
                    this.achievements = Some(index);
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

    fn achievement_totals(&self, library: &LibrarySnapshot) -> Option<AchievementTotals> {
        let index = self.achievements.as_ref()?;
        Some(index.totals(|k| game_of(k, library).is_some(), RECENT))
    }

    /// Concise fact for the Overview hero strip counting the period's unlocks.
    pub(super) fn period_achievements_summary(
        &self,
        period: Period,
        library: &LibrarySnapshot,
    ) -> Option<SharedString> {
        let index = self.achievements.as_ref()?;
        let today = Local::now().date_naive();
        let (from, until) = (day_start(period.start), day_start(period.end(today)));
        let count = index.unlocked_between(|k| game_of(k, library).is_some(), from, until);
        (count > 0).then(|| {
            text::count(
                "library.stats.overview.achievements_one",
                "library.stats.overview.achievements_other",
                count as u64,
            )
        })
    }

    pub(super) fn render_achievements_section(
        &self,
        library: &LibrarySnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let totals = self.achievement_totals(library).unwrap_or_default();
        let scanning = self.achievements_scanning;
        let hairline = hairline_color(cx);
        let check = Button::new("stats-achievements-scan")
            .ghost()
            .small()
            .rounded_full()
            .border_1()
            .border_color(hairline)
            .icon(Icon::new(IconName::RefreshCw))
            .label(t("library.stats.achievements.scan"))
            .loading(scanning)
            .disabled(scanning)
            .on_click(cx.listener(|this, _, window, cx| this.scan_achievements(window, cx)));
        let header = SectionTitle::new(t("library.stats.achievements.title")).trailing(check);

        if totals.games == 0 {
            return panel(cx)
                .gap_3()
                .child(header)
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t("library.stats.achievements.none")),
                )
                .into_any_element();
        }

        let icon_px = {
            let px: f32 = (window.rem_size() * 2.75 * window.scale_factor())
                .ceil()
                .into();
            px as u32
        };
        let rarest = totals
            .rarest
            .as_ref()
            .map(|(key, u)| self.render_rarest_spotlight(key, u, icon_px, library, cx));
        let recent: Vec<AnyElement> = totals
            .recent
            .iter()
            .enumerate()
            .map(|(ix, (key, u))| {
                self.render_recent_tile(
                    SharedString::from(format!("stats-unlock-{ix}")),
                    key,
                    u,
                    icon_px,
                    library,
                    cx,
                )
            })
            .collect();

        let summary_card = self.render_summary_card(&totals, cx);
        let muted = cx.theme().muted_foreground;

        panel(cx)
            .gap_4()
            .child(header)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_3()
                    .child(summary_card)
                    .children(rarest)
                    .when(!recent.is_empty(), |row| {
                        row.child(
                            v_flex()
                                .flex_grow(6.)
                                .flex_basis(rems(24.))
                                .min_w(rems(20.))
                                .gap_2()
                                .child(caption(t("library.stats.achievements.recent"), muted))
                                .child(div().grid().grid_cols(2).gap_2().children(recent)),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Left Bento tile: completion `ProgressCircle` + crisp tabular counters.
    fn render_summary_card(&self, totals: &AchievementTotals, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let percent = if totals.total == 0 {
            0.0
        } else {
            totals.unlocked as f32 / totals.total as f32 * 100.0
        };

        let ring = ProgressCircle::new("stats-achievements-ring")
            .size(rems(5.25))
            .color(theme.chart_2)
            .value(percent)
            .accessibility_label(t_args(
                "library.stats.achievements.completion",
                &[("percent", &format!("{}", percent.round() as u32))],
            ))
            .child(
                v_flex()
                    .items_center()
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_lg()
                            .font_extrabold()
                            .child(format!("{}%", percent.round() as u32)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("library.stats.achievements.done")),
                    ),
            );

        let stat_cell = |value: String, label: SharedString| {
            v_flex()
                .min_w(rems(5.2))
                .gap_0p5()
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_base()
                        .font_bold()
                        .truncate()
                        .child(value),
                )
                .child(div().text_xs().text_color(muted).truncate().child(label))
        };

        let mut stats = vec![
            stat_cell(
                totals.unlocked.to_string(),
                t_args(
                    "library.stats.achievements.unlocked_of",
                    &[("total", &totals.total.to_string())],
                ),
            ),
            stat_cell(
                totals.perfect.to_string(),
                text::count_word(
                    "library.stats.achievements.perfect_one",
                    "library.stats.achievements.perfect_other",
                    totals.perfect as u64,
                ),
            ),
            stat_cell(
                totals.games.to_string(),
                text::count_word(
                    "library.stats.achievements.games_one",
                    "library.stats.achievements.games_other",
                    totals.games as u64,
                ),
            ),
        ];
        if totals.points > 0 {
            stats.push(stat_cell(
                totals.points.to_string(),
                t("library.stats.achievements.points"),
            ));
        }
        if totals.hardcore > 0 {
            stats.push(stat_cell(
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
            .child(ring)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .flex_wrap()
                    .gap_x_4()
                    .gap_y_2()
                    .children(stats),
            )
            .into_any_element()
    }

    /// Middle Bento tile: amber/primary-tinted rarest unlock spotlight.
    fn render_rarest_spotlight(
        &self,
        key: &str,
        u: &Unlock,
        icon_px: u32,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game = game_of(key, library);
        let title = game
            .as_ref()
            .and_then(|g| library.get(g))
            .map(|g| g.title.clone())
            .unwrap_or_default();
        let image = (!u.icon.is_empty())
            .then(|| art_img(&u.icon, icon_px, true, cx))
            .flatten();

        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let accent = theme.warning;
        let accent_fg = legible(accent, &[theme.secondary, theme.muted], TEXT_CONTRAST, cx);
        let mono = theme.mono_font_family.clone();
        let hover_bg = accent.opacity(0.14);

        let rarity_pill = (u.rarity > 0.0).then(|| {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(accent.opacity(0.16))
                .border_1()
                .border_color(accent.opacity(0.36))
                .font_family(mono)
                .text_xs()
                .font_semibold()
                .text_color(accent_fg)
                .child(t_args(
                    "library.stats.achievements.rarity",
                    &[("percent", &format!("{:.1}", u.rarity))],
                ))
        });

        let artwork = div()
            .size(rems(3.0))
            .flex_shrink_0()
            .rounded(theme.radius)
            .overflow_hidden()
            .bg(accent.opacity(0.14))
            .border_1()
            .border_color(accent.opacity(0.32))
            .map(|d| match image {
                Some(img) => d.child(
                    img.image_cache(&self.images)
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                ),
                None => d
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Trophy).small().text_color(accent_fg)),
            });

        v_flex()
            .id("stats-rarest")
            .flex_grow(3.)
            .flex_basis(rems(15.))
            .min_w(rems(14.))
            .justify_between()
            .gap_3()
            .p_3p5()
            .rounded(theme.radius)
            .bg(accent.opacity(0.08))
            .border_1()
            .border_color(accent.opacity(0.28))
            .when(game.is_some(), |d| {
                d.keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(caption(t("library.stats.achievements.rarest"), accent_fg))
                    .children(rarity_pill),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .child(artwork)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .line_clamp(2)
                                    .child(u.name.clone()),
                            )
                            .when(!title.is_empty(), |col| {
                                col.child(div().text_xs().text_color(muted).truncate().child(title))
                            }),
                    ),
            )
            .when_some(game, |d, id| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_game_sheet(id.clone(), window, cx)
                }))
            })
            .into_any_element()
    }

    /// One compact recent unlock tile in the right-hand showcase grid.
    fn render_recent_tile(
        &self,
        id: SharedString,
        key: &str,
        u: &Unlock,
        icon_px: u32,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game = game_of(key, library);
        let title = game
            .as_ref()
            .and_then(|g| library.get(g))
            .map(|g| g.title.clone())
            .unwrap_or_default();
        let when = irori_core::util::parse_rfc3339(&u.at)
            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
            .map(|d| d.with_timezone(&Local).date_naive())
            .map(text::short_date)
            .unwrap_or_default();
        let image = (!u.icon.is_empty())
            .then(|| art_img(&u.icon, icon_px, true, cx))
            .flatten();

        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let hover = hover_wash(cx);
        let sub = if title.is_empty() {
            when
        } else {
            t_args(
                "library.stats.achievements.in_game",
                &[("title", &title), ("when", &when)],
            )
        };

        surface_inset(cx)
            .id(id)
            .flex()
            .flex_row()
            .min_w_0()
            .p_2()
            .gap_2p5()
            .items_center()
            .when(game.is_some(), |d| {
                d.keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
            })
            .child(
                div()
                    .size(rems(2.25))
                    .flex_shrink_0()
                    .rounded(theme.radius)
                    .overflow_hidden()
                    .bg(theme.muted)
                    .map(|d| match image {
                        Some(img) => d.child(
                            img.image_cache(&self.images)
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        ),
                        None => d
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::Trophy).xsmall().text_color(muted)),
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .child(u.name.clone()),
                    )
                    .child(div().text_xs().text_color(muted).truncate().child(sub)),
            )
            .when_some(game, |d, id| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_game_sheet(id.clone(), window, cx)
                }))
            })
            .into_any_element()
    }
}

fn caption(text: SharedString, color: Hsla) -> AnyElement {
    div()
        .text_xs()
        .font_bold()
        .text_color(color)
        .child(SharedString::from(text.to_uppercase()))
        .into_any_element()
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
