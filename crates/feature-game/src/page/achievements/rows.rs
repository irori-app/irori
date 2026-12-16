//! Individual achievement cards and DLC/set headings inside the virtualized list.

use gpui_kit::assets::IconName;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div, relative,
    rems,
};
use irori_core::achievement_sets::SetProgress;
use irori_core::{Achievement, AchievementKind};
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use super::render::small_pill;
use super::{ROW_REMS, RarityTier, SET_REMS};
use crate::load::format_day;
use crate::page::GamePage;

/// Icon side in rem for achievement row cards.
pub(super) const ICON_REMS: f32 = 2.6;

fn kind_badge(kind: AchievementKind, cx: &App) -> (SharedString, Hsla) {
    let theme = cx.theme();
    match kind {
        AchievementKind::Progression => (t("game.achievements.kind_progression"), theme.info),
        AchievementKind::WinCondition => (t("game.achievements.kind_win_condition"), theme.success),
        AchievementKind::Missable => (t("game.achievements.kind_missable"), theme.danger),
    }
}

impl GamePage {
    pub(super) fn render_achievement_row(
        &self,
        row: usize,
        a: &Achievement,
        icon_px: u32,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unlocked = a.is_unlocked();
        let hardcore = a.hardcore_unlocked_at.is_some();
        let unearnable = a.is_unearnable();
        let covered = !self.achievement_reveal.shows(a);
        let theme = cx.theme();
        let is_dark = theme.mode.is_dark();
        let (fg, muted, primary, bg) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.background,
        );
        let mono = theme.mono_font_family.clone();
        let hairline = irori_ui::surface::hairline_color(cx);
        let hover_bg = irori_ui::surface::hover_wash(cx);

        let icon_url = if unlocked || a.image_locked.is_empty() {
            &a.image_unlocked
        } else {
            &a.image_locked
        };
        let image = (!icon_url.is_empty() && !covered)
            .then(|| art_img(icon_url, icon_px, true, cx))
            .flatten();

        let icon_box = div()
            .size(rems(ICON_REMS))
            .flex_shrink_0()
            .relative()
            .rounded(rems(0.5))
            .overflow_hidden()
            .bg(if unlocked {
                primary.opacity(0.16)
            } else {
                fg.opacity(0.08)
            })
            .border_1()
            .border_color(if hardcore {
                primary.opacity(0.80)
            } else if unlocked {
                primary.opacity(0.45)
            } else {
                hairline
            })
            .map(|d| match image {
                Some(img) => d.child(
                    img.image_cache(&self.image_cache)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .when(!unlocked, |i| i.grayscale(true)),
                ),
                None => d.flex().items_center().justify_center().child(
                    Icon::new(if unlocked {
                        IconName::Trophy
                    } else {
                        IconName::Lock
                    })
                    .small()
                    .text_color(if unlocked { primary } else { muted }),
                ),
            })
            .when(!unlocked, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0p5()
                        .right_0p5()
                        .p_0p5()
                        .rounded_full()
                        .bg(gpui_kit::black().opacity(0.75))
                        .child(
                            Icon::new(IconName::Lock)
                                .xsmall()
                                .text_color(gpui_kit::white().opacity(0.88)),
                        ),
                )
            });

        let (name, description) = if covered {
            (
                t("game.achievements.hidden_name").to_string(),
                t("game.achievements.hidden_description").to_string(),
            )
        } else {
            (a.name.clone(), a.description.clone())
        };
        let kind_pill = (!covered)
            .then_some(a.kind)
            .flatten()
            .map(|k| kind_badge(k, cx));
        let progress = a
            .progress
            .filter(|p| p.is_finite() && !unlocked && !covered && !unearnable)
            .map(|p| p.clamp(0.0, 1.0));
        let rarity_pill = (a.rarity > 0.0).then(|| {
            let tier = RarityTier::classify(a.rarity);
            let accent = tier.color(cx);
            div()
                .flex_shrink_0()
                .px_2()
                .py_0p5()
                .rounded_full()
                .border_1()
                .bg(accent.opacity(if is_dark { 0.14 } else { 0.10 }))
                .border_color(accent.opacity(if is_dark { 0.45 } else { 0.34 }))
                .text_size(rems(0.68))
                .font_bold()
                .font_family(mono.clone())
                .text_color(accent)
                .child(format!("{:.1}%", a.rarity))
                .into_any_element()
        });
        let points = (a.points > 0).then(|| {
            let key = if a.points == 1 {
                "game.achievements.worth_one"
            } else {
                "game.achievements.worth_other"
            };
            t_args(key, &[("points", &a.points.to_string())])
        });
        let status: Option<SharedString> = if unlocked {
            Some(
                a.unlock_time()
                    .filter(|d| !d.is_empty())
                    .map(|d| {
                        t_args(
                            "game.achievements.unlocked_at",
                            &[("date", &format_day(d, now))],
                        )
                    })
                    .unwrap_or_else(|| t("game.achievements.unlocked")),
            )
        } else if unearnable {
            Some(t("game.achievements.needs_dlc"))
        } else {
            None
        };

        let meta_line: Option<SharedString> = match (points, status) {
            (Some(p), Some(s)) => Some(SharedString::from(format!("{p} · {s}"))),
            (Some(p), None) => Some(p),
            (None, Some(s)) => Some(s),
            (None, None) => None,
        };

        let id = a.id.clone();
        let row_bg = bg.opacity(if is_dark { 0.42 } else { 0.65 });
        let row_border = if unlocked {
            primary.opacity(0.28)
        } else {
            hairline
        };

        div()
            .w_full()
            .h(rems(ROW_REMS))
            .pb_1p5()
            .child(
                h_flex()
                    .id(("achievement-row", row))
                    .w_full()
                    .h_full()
                    .min_w_0()
                    .gap_3()
                    .px_3p5()
                    .py_2()
                    .items_center()
                    .rounded(rems(0.75))
                    .bg(row_bg)
                    .border_1()
                    .border_color(row_border)
                    .hover(move |s| s.bg(hover_bg))
                    .when(covered, |r| {
                        r.cursor_pointer()
                            .keyboard_focusable(cx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.achievement_reveal.ids.insert(id.clone());
                                cx.notify();
                            }))
                    })
                    .child(icon_box)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .min_w_0()
                                    .items_center()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_sm()
                                            .font_bold()
                                            .truncate()
                                            .text_color(if unlocked {
                                                fg
                                            } else {
                                                fg.opacity(0.84)
                                            })
                                            .child(name),
                                    )
                                    .when(hardcore, |d| {
                                        let tip = t("game.achievements.hardcore_badge");
                                        d.child(
                                            div()
                                                .id(("ach-hc", row))
                                                .flex_shrink_0()
                                                .size(rems(1.2))
                                                .rounded_full()
                                                .bg(primary.opacity(0.16))
                                                .border_1()
                                                .border_color(primary.opacity(0.45))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .tooltip(move |w, cx| {
                                                    gpui_kit::component::tooltip::Tooltip::new(
                                                        tip.clone(),
                                                    )
                                                    .build(w, cx)
                                                })
                                                .child(
                                                    Icon::new(IconName::Flame)
                                                        .xsmall()
                                                        .text_color(primary),
                                                ),
                                        )
                                    })
                                    .when_some(kind_pill, |d, (label, accent)| {
                                        d.child(small_pill(label, accent, is_dark))
                                    }),
                            )
                            .when(!description.trim().is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .truncate()
                                        .child(description),
                                )
                            })
                            .children(progress.map(|p| {
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .pt_0p5()
                                    .child(
                                        div().w(rems(8.)).child(
                                            Progress::new(("achievement-progress", row))
                                                .value(p * 100.0),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .text_color(muted)
                                            .child(format!("{}%", (p * 100.0).round() as u32)),
                                    )
                            })),
                    )
                    .child(
                        v_flex()
                            .flex_shrink_0()
                            .max_w(rems(13.))
                            .items_end()
                            .gap_1()
                            .children(rarity_pill)
                            .children(meta_line.map(|line| {
                                div().truncate().text_xs().text_color(muted).child(line)
                            })),
                    ),
            )
            .into_any_element()
    }
}

/// The heading of a set: its name, whether it is a DLC's, and its progress.
pub(super) fn render_set_heading(
    row: usize,
    set: &SetProgress,
    now: i64,
    cx: &mut Context<GamePage>,
) -> AnyElement {
    let theme = cx.theme();
    let is_dark = theme.mode.is_dark();
    let hairline = irori_ui::surface::hairline_color(cx);
    let name: SharedString = match &set.group {
        Some(g) if !g.name.trim().is_empty() => g.name.clone().into(),
        _ => t("game.achievements.set_other"),
    };
    let is_dlc = set.group.as_ref().is_some_and(|g| g.dlc_app_id.is_some());
    let badge = if set.unearnable() {
        Some((t("game.achievements.set_not_owned"), theme.muted_foreground))
    } else {
        is_dlc.then(|| (t("game.achievements.set_dlc"), theme.info))
    };
    let complete = set.complete();
    let fraction = if set.total == 0 {
        0.0
    } else {
        (set.unlocked as f32 / set.total as f32).clamp(0.0, 1.0)
    };
    let bar_color = if complete {
        theme.success
    } else if set.unearnable() {
        theme.muted_foreground
    } else {
        theme.primary
    };
    let status = match set.completed_at() {
        Some(at) => t_args(
            "game.achievements.set_completed_at",
            &[("date", &format_day(at, now))],
        ),
        None => SharedString::from(format!("{}/{}", set.unlocked, set.total)),
    };
    div()
        .w_full()
        .h(rems(SET_REMS))
        .pb_1p5()
        .child(
            h_flex()
                .id(("achievement-set", row))
                .w_full()
                .h_full()
                .gap_3()
                .px_3p5()
                .items_center()
                .rounded(rems(0.65))
                .bg(theme.secondary.opacity(if is_dark { 0.65 } else { 0.80 }))
                .border_1()
                .border_color(hairline)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(div().min_w_0().text_xs().font_bold().truncate().child(name))
                        .when_some(badge, |d, (label, accent)| {
                            d.child(small_pill(label, accent, is_dark))
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(rems(14.))
                        .truncate()
                        .text_xs()
                        .font_semibold()
                        .text_color(if complete {
                            theme.success
                        } else {
                            theme.muted_foreground
                        })
                        .child(status),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .w(rems(5.5))
                        .h(rems(0.32))
                        .rounded_full()
                        .bg(theme.foreground.opacity(0.14))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(fraction))
                                .rounded_full()
                                .bg(bar_color),
                        ),
                ),
        )
        .into_any_element()
}

/// Device pixels of an icon `rems` wide.
pub(super) fn icon_px(window: &Window, rems: f32) -> u32 {
    let px: f32 = (window.rem_size() * rems * window.scale_factor())
        .ceil()
        .into();
    px as u32
}
